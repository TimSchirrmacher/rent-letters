//! Zahlungserinnerung und Mahnung: offene Monatsmieten aus der Eingangskontrolle
//! (rent_check.arrear_months), Zahlungsfrist und auf Wunsch Verzugszinsen. Verschickt wird wie
//! bei allen Schreiben nur von Hand.
//!
//! Die Miete ist nach dem Kalender fällig. In Verzug kommt der Mieter deshalb am Tag danach, auch
//! ohne Mahnung (§ 286 Abs. 2 Nr. 1 BGB). Der Verzugszins liegt fünf Prozentpunkte über dem
//! Basiszinssatz (§ 288 Abs. 1 BGB), den index-sync von der Bundesbank holt.

use common::holidays;
use serde_json::{Value, json};
use tokio_postgres::GenericClient;

use crate::{
    contract::{Contract, Sender, is_missing_access},
    date::Date,
    form::{Check, Draft, Input, Kind, Outcome, finish, iso, lines},
    format::{amount_input, decimal, euro},
    steps::{self, Step},
    web::AppError,
};

/// Prozentpunkte über dem Basiszinssatz, in Hundertsteln
const SURCHARGE: i64 = 500;

/// Vorgeschlagene Zahlungsfrist in Tagen
const DEADLINE: i64 = 10;

/// Rückstand eines Mietverhältnisses laut Eingangskontrolle
#[derive(Clone, Debug, Default)]
pub struct Arrears {
    /// Cent, 0 ohne Rückstand
    pub total: i64,
    /// Offener Betrag je Monat, der älteste zuerst
    pub months: Vec<(Date, i64)>,
    /// Hinweis, wenn der Rückstand für eine fristlose Kündigung reicht, sonst leer
    pub termination: String,
    /// Fester Tag, bis zu dem die Miete da sein muss, `None` = dritter Werktag
    pub due_day: Option<i16>,
    /// Basiszinssatz ab einem Tag in Hundertstel Prozent, der älteste zuerst
    pub base_rates: Vec<(Date, i64)>,
}

/// Fehlt eine Tabelle oder ein Recht, bleibt der Teil leer
pub async fn load(db: &impl GenericClient, contract: i32) -> Result<Arrears, AppError> {
    let mut arrears = Arrears::default();
    let row = optional(
        db.query(
            // Der Hinweis zur Kündigung kommt erst mit rent-check 0.25
            "SELECT round(amount * 100)::bigint, coalesce(to_jsonb(a) ->> 'termination', '')
             FROM rent_check.arrears a WHERE contract_id = $1",
            &[&contract],
        )
        .await,
    )?;
    if let Some(row) = row.first() {
        arrears.total = row.get(0);
        arrears.termination = row.get(1);
    }
    arrears.months = optional(
        db.query(
            "SELECT to_char(month, 'YYYY-MM-DD'), round(open * 100)::bigint
             FROM rent_check.arrear_months WHERE contract_id = $1 ORDER BY month",
            &[&contract],
        )
        .await,
    )?
    .iter()
    .filter_map(|row| Some((Date::parse(row.get(0))?, row.get(1))))
    .collect();
    arrears.due_day = optional(
        db.query(
            "SELECT due_day FROM rent_check.contracts WHERE id = $1",
            &[&contract],
        )
        .await,
    )?
    .first()
    .and_then(|row| row.get(0));
    arrears.base_rates = optional(
        db.query(
            "SELECT to_char(valid_from, 'YYYY-MM-DD'), round(percent * 100)::bigint
             FROM indices.base_rates ORDER BY valid_from",
            &[],
        )
        .await,
    )?
    .iter()
    .filter_map(|row| Some((Date::parse(row.get(0))?, row.get(1))))
    .collect();
    Ok(arrears)
}

fn optional(
    rows: Result<Vec<tokio_postgres::Row>, tokio_postgres::Error>,
) -> Result<Vec<tokio_postgres::Row>, AppError> {
    match rows {
        Ok(rows) => Ok(rows),
        Err(error) if is_missing_access(&error) => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

impl Arrears {
    /// Letzter Tag für die Miete eines Monats
    fn due_on(&self, month: Date) -> Date {
        self.due_day.map_or_else(
            || holidays::rent_due(month),
            |day| month.first_of_month().add_days(i64::from(day) - 1),
        )
    }

    /// Verzugszinsen in Cent ab dem Tag nach der Fälligkeit bis einschließlich `until`, taggenau
    fn interest(&self, open: i64, due: Date, until: Date) -> i64 {
        // Nenner für Jahre mit 365 und 366 Tagen, dazu Prozent in Hundertsteln
        const SHARE: i128 = 365 * 366 * 10_000;
        let mut sum: i128 = 0;
        let mut day = due.add_days(1);
        while day <= until {
            let rate = self.rate(day).unwrap_or_default() + SURCHARGE;
            let leap = Date::new(day.year, 2, 29).is_some();
            sum += i128::from(open) * i128::from(rate) * if leap { 365 } else { 366 };
            day = day.add_days(1);
        }
        i64::try_from((sum + SHARE / 2) / SHARE).unwrap_or(i64::MAX)
    }

    /// Basiszinssatz an einem Tag
    fn rate(&self, day: Date) -> Option<i64> {
        let known = self.base_rates.iter().rev().find(|(from, _)| *from <= day);
        known.map(|(_, rate)| *rate)
    }
}

/// Nächster Werktag ohne Samstag
fn working_day(mut day: Date) -> Date {
    while !holidays::is_working_day(day, false) {
        day = day.add_days(1);
    }
    day
}

/// Bezeichnung der Stufe auf Deutsch und Englisch
pub fn stage_label(stage: &str, language: &str) -> &'static str {
    match (stage, language) {
        ("letzte", "en") => "Final demand for payment",
        ("letzte", _) => "Letzte Mahnung",
        ("mahnung", "en") => "Demand for payment",
        ("mahnung", _) => "Mahnung",
        (_, "en") => "Payment reminder",
        _ => "Zahlungserinnerung",
    }
}

/// Belegt ein neues Schreiben mit dem Rückstand vor
pub fn prefill(input: &mut Input, contract: &Contract) {
    let arrears = &contract.arrears;
    input.stufen = arrears
        .months
        .iter()
        .map(|(month, open)| Step::new(&month.iso_month(), &amount_input(*open)))
        .collect();
    // Was vor dem ersten kontrollierten Monat offen war, steht im Anfangssaldo
    let older = arrears.total - arrears.months.iter().map(|(_, open)| open).sum::<i64>();
    if older > 0 {
        input.mahn_weiteres_betrag = amount_input(older);
        input.mahn_weiteres = if contract.language == "en" {
            "Earlier arrears"
        } else {
            "Früherer Rückstand"
        }
        .into();
    }
    input.mahn_stufe = "erinnerung".into();
    input.mahn_frist = working_day(contract.today.add_days(DEADLINE)).iso();
}

/// Folgt auf ein früheres Schreiben zu demselben Rückstand: die nächste Stufe mit Bezug darauf.
/// `sent`: Es ist verschickt.
pub fn escalate(input: &mut Input, last: &Input, sent: bool) {
    let same = |step: &Step| input.stufen.iter().any(|other| other.monat == step.monat);
    if !sent || !last.stufen.iter().any(same) {
        return;
    }
    input.mahn_stufe = match last.mahn_stufe.as_str() {
        "mahnung" | "letzte" => "letzte",
        _ => "mahnung",
    }
    .into();
    input.mahn_bezug.clone_from(&last.datum);
    input.mahn_zinsen.clone_from(&last.mahn_zinsen);
}

/// Angemahnter Betrag ohne Zinsen
pub fn claimed(input: &Input) -> i64 {
    let amount = |text: &str| crate::format::parse_amount(text, false).ok().flatten();
    input
        .stufen
        .iter()
        .map(|step| step.betrag.as_str())
        .chain([input.mahn_weiteres_betrag.as_str()])
        .filter_map(amount)
        .sum()
}

/// „Mahnung: 1.160,00 € bis 12.01.2027“ für Listen
pub fn summary(input: &Input) -> String {
    let mut text = format!(
        "{}: {}",
        stage_label(&input.mahn_stufe, "de"),
        euro(claimed(input))
    );
    if let Some(deadline) = Date::parse(&input.mahn_frist) {
        text.push_str(&format!(" bis {deadline}"));
    }
    text
}

pub fn evaluate(
    mut check: Check,
    input: &Input,
    contract: &Contract,
    sender: &Sender,
    date: Option<Date>,
    contract_date: Option<Date>,
) -> Outcome {
    let arrears = &contract.arrears;
    let deadline = check.date(&input.mahn_frist, "Zahlungsfrist", true);
    let earlier = check.date(&input.mahn_bezug, "Früheres Schreiben vom", false);
    let mut months = steps::parse(&input.stufen).unwrap_or_else(|errors| {
        check.errors.extend(errors.into_iter().map(|error| {
            error
                .replace("Stufe", "Offener Monat")
                .replace("Miete", "Summe")
        }));
        Vec::new()
    });
    months.sort_by_key(|(month, _)| *month);
    for pair in months.windows(2) {
        if pair[0].0 == pair[1].0 {
            check.error(format!("{} steht doppelt da.", pair[0].0.short_month()));
        }
    }
    let other = check.number(&input.mahn_weiteres_betrag, "Weiterer Betrag", false);
    if other.is_some() {
        check.text(&input.mahn_weiteres, "Wofür der weitere Betrag offen ist");
    }
    if months.is_empty() && other.is_none() && check.errors.is_empty() {
        check.error("Es fehlt mindestens ein offener Betrag.");
    }
    let Some(date) = date else {
        return finish(check, None);
    };
    if let Some(deadline) = deadline {
        if deadline <= date {
            check.error("Die Zahlungsfrist liegt nicht nach dem Datum des Schreibens.");
        } else if date.days_until(deadline) < 7 {
            check.warn(
                "Die Zahlungsfrist ist kürzer als eine Woche, mit der Post bleibt wenig Zeit.",
            );
        }
    }
    if let Some(earlier) = earlier.filter(|earlier| *earlier > date) {
        check.error(format!(
            "Das frühere Schreiben vom {earlier} liegt nach diesem."
        ));
    }
    let with_interest = input.mahn_zinsen == "ja";
    if with_interest && arrears.base_rates.is_empty() {
        check.error(
            "Für Verzugszinsen fehlt der Basiszinssatz. index-sync holt ihn nach dem Update einmal \
             am Tag, bis dahin ohne Zinsen erzeugen.",
        );
    }
    if let Some((from, rate)) = arrears.base_rates.last()
        && with_interest
        && from.add_months(6) <= date
    {
        check.warn(format!(
            "Der Basiszinssatz ab {} ist noch nicht abgerufen, gerechnet ist mit {} % vom {from}.",
            from.add_months(6),
            decimal(*rate)
        ));
    }
    let mut rows: Vec<Value> = Vec::new();
    let mut interest = 0;
    for (month, open) in &months {
        let due = arrears.due_on(*month);
        if due >= date {
            check.error(format!(
                "Die Miete für {} ist erst am {due} fällig.",
                month.short_month()
            ));
            continue;
        }
        let rent = contract
            .history
            .at(*month)
            .map_or(0, |amount| amount.base + amount.prepayment);
        if *open > rent {
            check.warn(format!(
                "Für {} ist mehr offen als die Sollmiete von {}.",
                month.short_month(),
                euro(rent)
            ));
        }
        let own = if with_interest {
            arrears.interest(*open, due, date)
        } else {
            0
        };
        interest += own;
        check.fact(
            &format!("Offen für {}", month.short_month()),
            if with_interest {
                format!(
                    "{}, fällig am {due}, {} Tage Zinsen: {}",
                    euro(*open),
                    due.days_until(date),
                    euro(own)
                )
            } else {
                format!("{}, fällig am {due}", euro(*open))
            },
        );
        rows.push(json!({
            "monat": month.iso(),
            "faellig": due.iso(),
            "miete": rent,
            "offen": open,
            "zinsen": own,
        }));
    }
    if with_interest && other.is_some() {
        check.warn("Auf den weiteren Betrag sind keine Zinsen gerechnet.");
    }
    if let Some(other) = other {
        check.fact(input.mahn_weiteres.trim(), euro(other));
    }
    let sum = months.iter().map(|(_, open)| open).sum::<i64>() + other.unwrap_or_default();
    if with_interest {
        check.fact("Verzugszinsen", euro(interest));
    }
    check.fact("Zusammen", euro(sum + interest));
    let context = json!({
        "sprache": input.language(),
        "ansprache": input.tone().code(),
        "art": Kind::Reminder.slug(),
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
        "mahnung": {
            "stufe": stage(&input.mahn_stufe),
            "titel": stage_label(&input.mahn_stufe, input.language()),
            "bezug": iso(earlier),
            "monate": rows,
            "weiteres": other.map(|amount| json!({
                "text": input.mahn_weiteres.trim(),
                "betrag": amount,
            })),
            "summe": sum,
            "mit_zinsen": with_interest,
            "zinsen": interest,
            "gesamt": sum + interest,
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

/// Stufe aus dem Formular, unbekannte sind die Erinnerung
fn stage(text: &str) -> &str {
    if ["mahnung", "letzte"].contains(&text) {
        text
    } else {
        "erinnerung"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::{self, sample};

    fn d(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    fn arrears() -> Arrears {
        Arrears {
            base_rates: vec![
                (d("2023-07-01"), 312),
                (d("2024-01-01"), 362),
                (d("2024-07-01"), 337),
            ],
            ..Arrears::default()
        }
    }

    #[test]
    fn interest_follows_the_base_rate_by_day() {
        let arrears = arrears();
        // 1.000 €, sieben Tage 2023 zu 8,12 % und 30 Tage im Schaltjahr 2024 zu 8,62 %
        let expected: f64 = 100_000.0 * (0.0812 * 7.0 / 365.0 + 0.0862 * 30.0 / 366.0);
        assert_eq!(expected.round(), 862.0);
        assert_eq!(
            arrears.interest(100_000, d("2023-12-24"), d("2024-01-30")),
            862
        );
        // Am Tag der Fälligkeit noch keine
        assert_eq!(
            arrears.interest(100_000, d("2024-01-04"), d("2024-01-04")),
            0
        );
        // Ein ganzes halbes Jahr zu 8,37 %
        assert_eq!(
            arrears.interest(100_000, d("2024-06-30"), d("2024-12-31")),
            4_208
        );
    }

    fn run(change: impl FnOnce(&mut Input, &mut Contract)) -> Outcome {
        let mut contract = sample::contract();
        let mut input = sample::input(Kind::Reminder);
        change(&mut input, &mut contract);
        form::evaluate(Kind::Reminder, &input, &contract, &sample::sender())
    }

    #[test]
    fn prefills_open_months_and_older_debt() {
        let mut contract = sample::contract();
        contract.arrears.total = 200_000;
        let input = Input::prefill(Kind::Reminder, &contract, None, None);
        assert_eq!(
            input.stufen,
            [
                Step::new("2026-11", "380,00"),
                Step::new("2026-12", "880,00")
            ]
        );
        assert_eq!(input.mahn_weiteres, "Früherer Rückstand");
        assert_eq!(input.mahn_weiteres_betrag, "740,00");
        assert_eq!(input.mahn_stufe, "erinnerung");
        // Zehn Tage nach dem 16.12. ist der zweite Weihnachtstag, danach kommt Montag
        assert_eq!(input.mahn_frist, "2026-12-28");
        assert_eq!(
            summary(&input),
            "Zahlungserinnerung: 2.000,00\u{a0}€ bis 28.12.2026"
        );
    }

    #[test]
    fn follows_an_earlier_reminder() {
        let contract = sample::contract();
        let new = || Input::prefill(Kind::Reminder, &contract, None, None);
        let last = |stage: &str| Input {
            mahn_stufe: stage.into(),
            datum: "2026-12-07".into(),
            mahn_zinsen: "ja".into(),
            stufen: vec![Step::new("2026-11", "380")],
            ..Input::default()
        };
        for (before, after) in [
            ("erinnerung", "mahnung"),
            ("mahnung", "letzte"),
            ("letzte", "letzte"),
        ] {
            let mut input = new();
            escalate(&mut input, &last(before), true);
            assert_eq!(input.mahn_stufe, after);
            assert_eq!(input.mahn_bezug, "2026-12-07");
            assert_eq!(input.mahn_zinsen, "ja");
        }
        // Nicht verschickt oder ein anderer Rückstand: von vorn
        let mut input = new();
        escalate(&mut input, &last("mahnung"), false);
        assert_eq!(input.mahn_stufe, "erinnerung");
        let old = Input {
            stufen: vec![Step::new("2025-01", "380")],
            ..last("mahnung")
        };
        escalate(&mut input, &old, true);
        assert_eq!(
            (input.mahn_stufe.as_str(), input.mahn_bezug.as_str()),
            ("erinnerung", "")
        );
    }

    #[test]
    fn adds_up_the_claim() {
        let outcome = run(|input, _| input.mahn_zinsen = "ja".into());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let context = outcome.draft.unwrap().context;
        let claim = &context["mahnung"];
        assert_eq!(claim["monate"][0]["monat"], "2026-11-01");
        assert_eq!(claim["monate"][0]["faellig"], "2026-11-04");
        assert_eq!(claim["monate"][0]["miete"], 88_000);
        assert_eq!(claim["summe"], 126_000);
        // 380 € für 42 Tage und 880 € für 13 Tage zu 6,52 %
        assert_eq!(claim["monate"][0]["zinsen"], 285);
        assert_eq!(claim["monate"][1]["zinsen"], 204);
        assert_eq!(claim["gesamt"], 126_489);
        let outcome = run(|_, _| {});
        let context = outcome.draft.unwrap().context;
        assert_eq!(context["mahnung"]["zinsen"], 0);
        assert_eq!(context["mahnung"]["gesamt"], 126_000);
    }

    #[test]
    fn rejects_what_is_not_due() {
        let errors = |change: fn(&mut Input, &mut Contract)| run(change).errors.join(" ");
        for (error, message) in [
            (
                errors(|input, _| input.stufen.push(Step::new("2027-01", "880"))),
                "Die Miete für 01/2027 ist erst am 06.01.2027 fällig.",
            ),
            (
                errors(|input, _| input.stufen.push(Step::new("2026-11", "1"))),
                "11/2026 steht doppelt da.",
            ),
            (
                errors(|input, _| input.stufen[0].betrag = "viel".into()),
                "Offener Monat ab 11/2026",
            ),
            (
                errors(|input, _| input.mahn_frist = "2026-12-16".into()),
                "Die Zahlungsfrist liegt nicht nach dem Datum",
            ),
            (
                errors(|input, _| input.stufen.clear()),
                "Es fehlt mindestens ein offener Betrag.",
            ),
            (
                errors(|input, contract| {
                    input.mahn_zinsen = "ja".into();
                    contract.arrears.base_rates.clear();
                }),
                "fehlt der Basiszinssatz",
            ),
        ] {
            assert!(error.contains(message), "{error}");
        }
        let outcome = run(|input, contract| {
            input.datum = "2027-01-04".into();
            input.mahn_frist = "2027-01-08".into();
            input.mahn_zinsen = "ja".into();
            input.stufen[0].betrag = "900".into();
            contract.arrears.base_rates.pop();
        });
        let warnings = outcome.warnings.join(" ");
        for text in [
            "kürzer als eine Woche",
            "mehr offen als die Sollmiete von 880,00\u{a0}€",
            "Basiszinssatz ab 01.07.2026 ist noch nicht abgerufen",
        ] {
            assert!(warnings.contains(text), "{warnings}");
        }
    }
}
