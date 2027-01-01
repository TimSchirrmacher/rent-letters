//! Kautionsabrechnung nach dem Auszug: Eingänge und Zinsen aus der Eingangskontrolle
//! (rent_check.deposits), Abzüge und ein Einbehalt für die ausstehende Betriebskostenabrechnung
//! aus dem Formular. Die Abzüge trägt das Schreiben dort ein und nimmt sie mit dem Löschen wieder
//! heraus. Die Auszahlung steht erst mit der Überweisung dort.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::GenericClient;

use crate::{
    contract::{Contract, Sender, is_missing_access},
    date::Date,
    form::{Check, Draft, Input, Kind, Outcome, finish, iso, lines},
    format::{amount_input, euro, parse_amount},
    web::AppError,
};

/// Wert von `aktion` für eine neue Zeile ohne JavaScript
pub const ADD: &str = "abzug-neu";
/// Präfix von `aktion` zum Entfernen der Zeile mit dem Index dahinter
pub const REMOVE: &str = "abzug-entfernen-";

/// Tage bis zur Nachzahlung, wenn die Abzüge höher sind als die Kaution
const DEADLINE: i64 = 14;

/// Kaution eines Mietverhältnisses laut Eingangskontrolle, Beträge in Cent
#[derive(Clone, Debug, Default)]
pub struct Deposit {
    /// `account`, `pledge`, `guarantee` oder `open` wie in rent_check.deposits, leer = nicht
    /// erfasst
    pub kind: String,
    pub received: i64,
    pub interest: i64,
    /// Schon ausgezahlt
    pub paid_out: i64,
    /// Abzüge, die nicht aus einer Kautionsabrechnung stammen
    pub deductions: Vec<(String, i64)>,
}

/// Fehlt eine Tabelle oder ein Recht, gilt die Kaution als nicht erfasst
pub async fn load(db: &impl GenericClient, contract: i32) -> Result<Deposit, AppError> {
    let kind = match db
        .query_opt(
            "SELECT kind FROM rent_check.deposits WHERE contract_id = $1",
            &[&contract],
        )
        .await
    {
        Ok(Some(row)) => row.get(0),
        Ok(None) => return Ok(Deposit::default()),
        Err(error) if is_missing_access(&error) => return Ok(Deposit::default()),
        Err(error) => return Err(error.into()),
    };
    let mut deposit = Deposit {
        kind,
        ..Deposit::default()
    };
    for row in db
        .query(
            "SELECT kind, note, round(amount * 100)::bigint FROM rent_check.deposit_entries
             WHERE contract_id = $1 AND letter_id IS NULL ORDER BY booked_on, id",
            &[&contract],
        )
        .await?
    {
        let amount: i64 = row.get(2);
        match row.get(0) {
            "payment" => deposit.received += amount,
            "interest" => deposit.interest += amount,
            "payout" => deposit.paid_out += amount,
            _ => deposit.deductions.push((row.get(1), amount)),
        }
    }
    Ok(deposit)
}

/// Abzug, wie eingegeben
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Deduction {
    pub text: String,
    pub betrag: String,
}

impl Deduction {
    fn new(text: &str, cents: i64) -> Self {
        Self {
            text: text.into(),
            betrag: amount_input(cents),
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.betrag.is_empty()
    }
}

/// Zeile im Formular
pub struct Row {
    pub item: Deduction,
    pub remove: String,
}

pub fn rows(items: &[Deduction], extra: bool) -> Vec<Row> {
    items
        .iter()
        .cloned()
        .chain(extra.then(Deduction::default))
        .enumerate()
        .map(|(index, item)| Row {
            item,
            remove: format!("{REMOVE}{index}"),
        })
        .collect()
}

/// Liest die Zeilen aus den Formularfeldern und gibt die übrigen Felder zurück
pub fn from_fields(fields: Vec<(String, String)>) -> (Vec<Deduction>, Vec<(String, String)>) {
    let removed = fields
        .iter()
        .find(|(key, _)| key == "aktion")
        .and_then(|(_, value)| value.strip_prefix(REMOVE)?.parse::<usize>().ok());
    let (mut texts, mut amounts, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for (key, value) in fields {
        match key.as_str() {
            "abzug_text" => texts.push(value.trim().to_owned()),
            "abzug_betrag" => amounts.push(value.trim().to_owned()),
            _ => rest.push((key, value)),
        }
    }
    amounts.resize(texts.len(), String::new());
    let items = texts
        .into_iter()
        .zip(amounts)
        .enumerate()
        .filter(|(index, _)| Some(*index) != removed)
        .map(|(_, (text, betrag))| Deduction { text, betrag })
        .filter(|item| !item.is_empty())
        .collect();
    (items, rest)
}

/// Belegt ein neues Schreiben mit der Kaution und offenen Mieten vor
pub fn prefill(input: &mut Input, contract: &Contract) {
    let deposit = &contract.deposit;
    let english = contract.language == "en";
    input.kaution_art = match deposit.kind.as_str() {
        kind @ ("pledge" | "guarantee") => kind,
        _ => "money",
    }
    .into();
    if input.kaution_art == "money" && deposit.received > 0 {
        input.kaution_betrag = amount_input(deposit.received);
        input.kaution_zinsen = amount_input(deposit.interest);
    }
    let mut items: Vec<Deduction> = deposit
        .deductions
        .iter()
        .map(|(text, amount)| Deduction::new(text, *amount))
        .collect();
    let arrears = &contract.arrears;
    let mut older = arrears.total;
    for (month, open) in &arrears.months {
        older -= open;
        let text = if english {
            format!("Outstanding rent {}", month.month_name_en())
        } else {
            format!("Offene Miete {}", month.month_name())
        };
        items.push(Deduction::new(&text, *open));
    }
    if older > 0 {
        let text = if english {
            "Earlier arrears"
        } else {
            "Früherer Rückstand"
        };
        items.push(Deduction::new(text, older));
    }
    if deposit.paid_out > 0 {
        let text = if english {
            "Already refunded"
        } else {
            "Bereits ausgezahlt"
        };
        items.push(Deduction::new(text, deposit.paid_out));
    }
    input.kaution_abzuege = items;
    input.kaution_frist = contract.today.add_days(DEADLINE).iso();
}

fn cents(text: &str) -> i64 {
    parse_amount(text, false).ok().flatten().unwrap_or(0)
}

/// Auszahlung in Cent, negativ = der Mieter zahlt nach
pub fn payout(input: &Input) -> i64 {
    let deductions: i64 = input
        .kaution_abzuege
        .iter()
        .map(|item| cents(&item.betrag))
        .sum();
    cents(&input.kaution_betrag) + cents(&input.kaution_zinsen)
        - deductions
        - cents(&input.kaution_einbehalt)
}

/// „Auszahlung 1.034,00 €“ für Listen
pub fn summary(input: &Input) -> String {
    match payout(input) {
        0 if input.kaution_art != "money" => "Sicherheit zurück".into(),
        amount if amount < 0 => format!("Nachzahlung {}", euro(-amount)),
        amount => format!("Auszahlung {}", euro(amount)),
    }
}

pub fn title(input: &Input) -> &'static str {
    if input.language() == "en" {
        "Statement of your rental deposit"
    } else {
        input.tone().pick(
            "Abrechnung Ihrer Kaution",
            "Abrechnung deiner Kaution",
            "Abrechnung eurer Kaution",
        )
    }
}

pub fn evaluate(
    mut check: Check,
    input: &Input,
    contract: &Contract,
    sender: &Sender,
    date: Option<Date>,
    contract_date: Option<Date>,
) -> Outcome {
    let money = input.kaution_art == "money";
    let received = if money {
        check.number(&input.kaution_betrag, "Eingezahlte Kaution", true)
    } else {
        Some(0)
    };
    let interest = check
        .number(&input.kaution_zinsen, "Zinsen", false)
        .filter(|_| money)
        .unwrap_or(0);
    let mut deductions: Vec<(&str, i64)> = Vec::new();
    for item in &input.kaution_abzuege {
        let text = item.text.trim();
        if text.is_empty() {
            check.error("Bei einem Abzug fehlt, wofür er ist.");
        }
        if let Some(amount) = check.number(&item.betrag, &format!("Abzug „{text}“"), true) {
            deductions.push((text, amount));
        }
    }
    let retained = check
        .number(&input.kaution_einbehalt, "Einbehalt", false)
        .filter(|_| money)
        .unwrap_or(0);
    let returned = check.date(&input.kaution_rueckgabe, "Rückgabe der Wohnung", false);
    let deadline = check.date(&input.kaution_frist, "Frist für eine Nachzahlung", false);
    let end = contract.history.end.map(Date::last_of_month);
    let (Some(date), Some(received)) = (date, received) else {
        return finish(check, None);
    };
    match end {
        None => check.warn(
            "Das Mietverhältnis läuft in der Eingangskontrolle noch. Dort zuerst den letzten Monat \
             eintragen.",
        ),
        Some(end) if end >= date => check.warn(format!(
            "Das Mietverhältnis endet erst am {end}. Vorher muss die Kaution nicht abgerechnet \
             werden."
        )),
        Some(end) => {
            let last = end.first_of_month().add_months(6).last_of_month();
            if date > last && !deductions.is_empty() {
                check.warn(
                    "Seit dem Mietende sind mehr als sechs Monate vergangen. Ansprüche wegen \
                     Schäden an der Wohnung sind dann verjährt (§ 548 Abs. 1 BGB). Gegen die \
                     Kaution aufrechnen lässt sich trotzdem, wenn sie vorher entstanden sind \
                     (§ 215 BGB).",
                );
            }
        }
    }
    let sum: i64 = deductions.iter().map(|(_, amount)| amount).sum();
    let rest = received + interest - sum;
    if retained > 0 && retained > rest {
        check.error(format!(
            "Einbehalten lässt sich höchstens, was nach den Abzügen übrig ist: {}.",
            euro(rest.max(0))
        ));
    }
    let known = &contract.deposit;
    if money && !known.kind.is_empty() && (received, interest) != (known.received, known.interest) {
        check.warn(format!(
            "In der Eingangskontrolle stehen {} Kaution und {} Zinsen.",
            euro(known.received),
            euro(known.interest)
        ));
    }
    if money && interest == 0 {
        check.warn(
            "Es sind keine Zinsen eingetragen. Bei Wohnungen stehen dem Mieter die Zinsen eines \
             Sparkontos zu (§ 551 Abs. 3 BGB).",
        );
    }
    let result = rest - retained;
    if result < 0 && deadline.is_none() {
        check.error("Bei einer Nachzahlung fehlt die Frist.");
    }
    if let Some(deadline) = deadline.filter(|deadline| result < 0 && *deadline <= date) {
        check.error(format!(
            "Die Frist {deadline} liegt nicht nach dem Datum des Schreibens."
        ));
    }
    if money {
        check.fact("Kaution mit Zinsen", euro(received + interest));
    }
    check.fact("Abzüge", euro(sum));
    if retained > 0 {
        check.fact("Einbehalt", euro(retained));
    }
    check.fact(
        if result < 0 {
            "Nachzahlung"
        } else {
            "Auszahlung"
        },
        euro(result.abs()),
    );
    let deductions: Vec<Value> = deductions
        .iter()
        .map(|(text, amount)| json!({"text": text, "betrag": amount}))
        .collect();
    let context = json!({
        "sprache": input.language(),
        "ansprache": input.tone().code(),
        "art": Kind::Deposit.slug(),
        "datum": date.iso(),
        "ort": sender.city.trim(),
        "zugang": "",
        "ab": date.first_of_month().iso(),
        "empfaenger": input.empfaenger.trim(),
        "anrede": input.anrede.trim(),
        "mietsache": input.mietsache.trim(),
        "vertrag_vom": iso(contract_date),
        "klausel": "",
        "zusatz": input.zusatz.trim(),
        "anlagen": lines(&input.anlagen),
        "mieter": contract.tenant,
        "einheit": contract.unit,
        "objekt": contract.property,
        "absender": sender.context(),
        "kaution": {
            "titel": title(input),
            "art": if money { "money" } else { input.kaution_art.as_str() },
            "ende": iso(end),
            "rueckgabe": iso(returned),
            "eingezahlt": received,
            "zinsen": interest,
            "abzuege": deductions,
            "summe_abzuege": sum,
            "einbehalt": retained,
            "einbehalt_grund": input.kaution_einbehalt_grund.trim(),
            "auszahlung": result.max(0),
            "nachzahlung": (-result).max(0),
            "iban": input.kaution_iban.trim(),
            "frist": iso(deadline),
        },
    });
    let draft = Draft {
        date,
        effective: date.first_of_month(),
        old_base: 0,
        new_base: 0,
        prepayment: 0,
        prepayment_changed: false,
        note: String::new(),
        context,
    };
    finish(check, Some(draft))
}

/// Trägt die Abzüge des Schreibens in die Eingangskontrolle ein und ersetzt die einer früheren
/// Fassung. Ohne erfasste Kaution, Tabelle oder Recht gibt es nichts zu tun.
pub async fn record(
    db: &impl GenericClient,
    contract: i32,
    letter: i32,
    date: Date,
    input: &Input,
) -> Result<(), AppError> {
    if !forget(db, letter).await? {
        return Ok(());
    }
    for item in &input.kaution_abzuege {
        // Was schon von Hand eingetragen oder bis zum Schreiben ausgezahlt ist, darf nicht
        // doppelt zählen
        db.execute(
            "INSERT INTO rent_check.deposit_entries
                 (contract_id, booked_on, kind, amount, note, letter_id)
             SELECT d.contract_id, current_date, 'deduction', $2::bigint / 100.0, $3, $4
             FROM rent_check.deposits d
             WHERE d.contract_id = $1 AND $2::bigint > 0
               AND NOT EXISTS (SELECT FROM rent_check.deposit_entries e
                               WHERE e.contract_id = $1 AND e.letter_id IS NULL
                                 AND e.kind = 'deduction' AND e.note = $3
                                 AND round(e.amount * 100)::bigint = $2)
               AND $2 IS DISTINCT FROM (
                   SELECT round(sum(e.amount) * 100)::bigint FROM rent_check.deposit_entries e
                   WHERE e.contract_id = $1 AND e.kind = 'payout'
                     AND e.booked_on <= $5::text::date)",
            &[
                &contract,
                &cents(&item.betrag),
                &item.text.trim(),
                &letter,
                &date.iso(),
            ],
        )
        .await?;
    }
    Ok(())
}

/// Nimmt die Abzüge eines Schreibens wieder heraus. `false`: kein Schreibrecht
pub async fn forget(db: &impl GenericClient, letter: i32) -> Result<bool, AppError> {
    let allowed: bool = db
        .query_one(
            "SELECT coalesce(has_table_privilege(t, 'INSERT') AND has_table_privilege(t, 'DELETE'),
                             false)
             FROM to_regclass('rent_check.deposit_entries') t",
            &[],
        )
        .await?
        .get(0);
    if allowed {
        db.execute(
            "DELETE FROM rent_check.deposit_entries WHERE letter_id = $1",
            &[&letter],
        )
        .await?;
    }
    Ok(allowed)
}
