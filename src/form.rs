//! Eingaben für ein Schreiben, ihre Prüfung nach den Regeln des BGB und die Daten für die Vorlage.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    contract::{Contract, Sender},
    date::Date,
    format::{euro, parse_amount},
    legal,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Graduated,
    Index,
    Comparable,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Graduated, Kind::Index, Kind::Comparable];

    /// Aus der Adresse: staffel, index, vergleich
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == slug)
    }

    /// Aus der Datenbank: graduated, index, comparable
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Graduated => "staffel",
            Self::Index => "index",
            Self::Comparable => "vergleich",
        }
    }

    /// Wie `reason` in rent_check.amounts
    pub fn code(self) -> &'static str {
        match self {
            Self::Graduated => "graduated",
            Self::Index => "index",
            Self::Comparable => "comparable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Graduated => "Staffelmiete",
            Self::Index => "Indexmiete",
            Self::Comparable => "Vergleichsmiete",
        }
    }

    pub fn template(self) -> &'static str {
        match self {
            Self::Graduated => "staffel.tex",
            Self::Index => "index.tex",
            Self::Comparable => "vergleich.tex",
        }
    }
}

/// Alle Felder des Formulars als Text, so wie sie im Browser stehen. Wird beim Schreiben
/// gespeichert, damit es sich ändern und neu erzeugen lässt.
#[derive(Clone, Default, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Input {
    #[serde(skip_serializing)]
    pub aktion: String,
    pub empfaenger: String,
    pub anrede: String,
    pub mietsache: String,
    pub datum: String,
    pub zugang: String,
    /// Erster Monat der neuen Miete, JJJJ-MM. Bei Index- und Vergleichsmiete optional für
    /// einen späteren Monat als den frühestmöglichen.
    pub ab: String,
    pub vertrag_vom: String,
    pub klausel: String,
    pub neue_kaltmiete: String,
    pub zusatz: String,
    pub anlagen: String,
    /// "ja", wenn die neue Kaltmiete in der Eingangskontrolle hinterlegt werden soll
    pub hinterlegen: String,
    // Indexmiete
    pub index_basis: String,
    pub index_alt: String,
    pub index_alt_monat: String,
    pub index_neu: String,
    pub index_neu_monat: String,
    // Vergleichsmiete
    pub flaeche: String,
    pub zuschlag: String,
    pub zuschlag_text: String,
    pub vergleichsmiete: String,
    pub kappung: String,
    pub ausgangsmiete: String,
    pub begruendung: String,
    pub mietspiegel: String,
    pub mietspiegel_qualifiziert: String,
    pub einordnung: String,
    pub spanne_von: String,
    pub spanne_bis: String,
    pub erlaeuterung: String,
    pub wohnungen: String,
    pub gutachter: String,
    pub gutachten_vom: String,
    pub datenbank: String,
    pub auskunft_vom: String,
    pub qualifizierter_mietspiegel: String,
}

impl Input {
    pub fn record(&self) -> bool {
        self.hinterlegen == "ja"
    }

    /// Vorschlag für ein neues Schreiben: aus dem letzten Schreiben zum selben Mietverhältnis,
    /// sonst aus Mietverhältnis und Stammdaten
    pub fn prefill(
        kind: Kind,
        contract: &Contract,
        last: Option<&Input>,
        last_same_kind: Option<&Input>,
    ) -> Self {
        let today = contract.today;
        let mut input = Self {
            empfaenger: contract.recipient(),
            anrede: "Sehr geehrte Damen und Herren,".into(),
            mietsache: contract.description(),
            datum: today.iso(),
            zugang: today.add_days(3).iso(),
            hinterlegen: "ja".into(),
            index_basis: "2020".into(),
            kappung: "20".into(),
            begruendung: "mietspiegel".into(),
            flaeche: contract
                .area
                .map(crate::format::amount_input)
                .unwrap_or_default(),
            ..Self::default()
        };
        if let Some(last) = last {
            input.empfaenger.clone_from(&last.empfaenger);
            input.anrede.clone_from(&last.anrede);
            input.mietsache.clone_from(&last.mietsache);
            input.vertrag_vom.clone_from(&last.vertrag_vom);
        }
        if let Some(last) = last_same_kind {
            input.klausel.clone_from(&last.klausel);
            match kind {
                Kind::Graduated => {}
                Kind::Index => {
                    input.index_basis.clone_from(&last.index_basis);
                    input.index_alt.clone_from(&last.index_neu);
                    input.index_alt_monat.clone_from(&last.index_neu_monat);
                }
                Kind::Comparable => {
                    let keep = Self {
                        empfaenger: input.empfaenger.clone(),
                        anrede: input.anrede.clone(),
                        mietsache: input.mietsache.clone(),
                        vertrag_vom: input.vertrag_vom.clone(),
                        datum: input.datum.clone(),
                        zugang: input.zugang.clone(),
                        hinterlegen: input.hinterlegen.clone(),
                        index_basis: input.index_basis.clone(),
                        ..last.clone()
                    };
                    input = Self {
                        ab: String::new(),
                        neue_kaltmiete: String::new(),
                        ausgangsmiete: String::new(),
                        zusatz: String::new(),
                        ..keep
                    };
                }
            }
        }
        if kind == Kind::Graduated {
            // Nächste hinterlegte Änderung der Kaltmiete, am liebsten eine Staffel
            let month = today.first_of_month();
            let current = contract.history.at(month).map(|amount| amount.base);
            let upcoming: Vec<_> = contract
                .history
                .amounts
                .iter()
                .filter(|amount| amount.from > month && Some(amount.base) != current)
                .collect();
            let next = upcoming
                .iter()
                .find(|amount| amount.reason == "graduated")
                .or(upcoming.first());
            if let Some(next) = next {
                input.ab = next.from.iso_month();
                input.neue_kaltmiete = crate::format::amount_input(next.base);
            }
        }
        input
    }
}

/// Ergebnis der Prüfung
#[derive(Default)]
pub struct Outcome {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Berechnete Werte für die Anzeige
    pub facts: Vec<(String, String)>,
    pub draft: Option<Draft>,
}

/// Alles für das Erzeugen eines Schreibens
pub struct Draft {
    pub date: Date,
    pub effective: Date,
    pub old_base: i64,
    pub new_base: i64,
    pub prepayment: i64,
    /// Vermerk zur Sollmiete in der Eingangskontrolle
    pub note: String,
    /// Daten für die Vorlage
    pub context: Value,
}

struct Check {
    errors: Vec<String>,
    warnings: Vec<String>,
    facts: Vec<(String, String)>,
}

impl Check {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    fn fact(&mut self, label: &str, value: impl Into<String>) {
        self.facts.push((label.to_owned(), value.into()));
    }

    fn date(&mut self, value: &str, label: &str, required: bool) -> Option<Date> {
        if value.trim().is_empty() {
            if required {
                self.error(format!("{label} fehlt."));
            }
            return None;
        }
        let date = Date::parse(value);
        if date.is_none() {
            self.error(format!(
                "{label}: „{}“ ist kein gültiges Datum.",
                value.trim()
            ));
        }
        date
    }

    fn month(&mut self, value: &str, label: &str, required: bool) -> Option<Date> {
        if value.trim().is_empty() {
            if required {
                self.error(format!("{label} fehlt."));
            }
            return None;
        }
        let month = Date::parse_month(value);
        if month.is_none() {
            self.error(format!(
                "{label}: „{}“ ist kein gültiger Monat (JJJJ-MM).",
                value.trim()
            ));
        }
        month
    }

    /// Betrag oder Dezimalzahl in Hundertsteln, größer als 0
    fn number(&mut self, value: &str, label: &str, required: bool) -> Option<i64> {
        match parse_amount(value, false) {
            Ok(Some(number)) if number > 0 => Some(number),
            Ok(Some(_)) => {
                self.error(format!("{label} muss größer als 0 sein."));
                None
            }
            Ok(None) => {
                if required {
                    self.error(format!("{label} fehlt."));
                }
                None
            }
            Err(message) => {
                self.error(format!("{label}: {message}."));
                None
            }
        }
    }

    fn text(&mut self, value: &str, label: &str) -> String {
        let value = value.trim();
        if value.is_empty() {
            self.error(format!("{label} fehlt."));
        }
        value.to_owned()
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn iso(date: Option<Date>) -> String {
    date.map(Date::iso).unwrap_or_default()
}

/// Prüft die Eingaben und berechnet die neue Miete. Ohne Fehler enthält das Ergebnis den
/// Entwurf mit den Daten für die Vorlage.
pub fn evaluate(kind: Kind, input: &Input, contract: &Contract, sender: &Sender) -> Outcome {
    let mut check = Check {
        errors: Vec::new(),
        warnings: Vec::new(),
        facts: Vec::new(),
    };
    if !sender.is_complete() {
        check.error(
            "Der Absender ist unvollständig: Name und Anschrift unter „Absender“ eintragen.",
        );
    }
    let recipient = check.text(&input.empfaenger, "Empfänger");
    if lines(&recipient).len() > 8 {
        check.error("Die Anschrift hat mehr als 8 Zeilen.");
    }
    check.text(&input.anrede, "Anrede");
    check.text(&input.mietsache, "Mietsache");
    let date = check.date(&input.datum, "Datum des Schreibens", true);
    let contract_date = check.date(&input.vertrag_vom, "Mietvertrag vom", false);
    let receipt = if kind == Kind::Graduated {
        None
    } else {
        let receipt = check.date(&input.zugang, "Zugang beim Mieter", true);
        if let (Some(receipt), Some(date)) = (receipt, date)
            && receipt < date
        {
            check.error("Der Zugang kann nicht vor dem Datum des Schreibens liegen.");
        }
        receipt
    };
    let chosen = check.month(&input.ab, "Neue Miete ab", kind == Kind::Graduated);

    let effective = match kind {
        Kind::Graduated => chosen,
        Kind::Index | Kind::Comparable => receipt.map(|receipt| {
            let earliest = if kind == Kind::Index {
                legal::index_effective(receipt)
            } else {
                legal::comparable_effective(receipt)
            };
            match chosen {
                Some(month) if month < earliest => {
                    check.error(format!(
                        "Bei Zugang am {receipt} gilt die neue Miete frühestens ab {} ({}).",
                        earliest,
                        if kind == Kind::Index {
                            "§ 557b Abs. 3 BGB: übernächster Monat nach Zugang"
                        } else {
                            "§ 558b Abs. 1 BGB: dritter Monat nach Zugang"
                        }
                    ));
                    earliest
                }
                Some(month) => month,
                None => earliest,
            }
        }),
    };
    let (Some(date), Some(effective)) = (date, effective) else {
        return finish(check, None);
    };

    let history = &contract.history;
    if effective < history.start {
        check.error(format!(
            "Das Mietverhältnis beginnt erst {}.",
            history.start.short_month()
        ));
    }
    if let Some(end) = history.end
        && effective > end
    {
        check.error(format!(
            "Das Mietverhältnis endet {}, vor der neuen Miete.",
            end.short_month()
        ));
    }
    let Some(old) = history.before(effective).cloned() else {
        check.error(format!(
            "In der Eingangskontrolle ist vor {} keine Sollmiete hinterlegt.",
            effective.short_month()
        ));
        return finish(check, None);
    };
    let prepayment = history
        .at(effective)
        .map_or(old.prepayment, |amount| amount.prepayment);
    let since = history.unchanged_since(effective);
    check.fact("Kaltmiete bisher", euro(old.base));
    check.fact("Unverändert seit", since.to_string());
    check.fact("Neue Miete ab", effective.to_string());

    let mut context = json!({
        "art": kind.slug(),
        "datum": date.iso(),
        "zugang": iso(receipt),
        "ab": effective.iso(),
        "empfaenger": input.empfaenger.trim(),
        "anrede": input.anrede.trim(),
        "mietsache": input.mietsache.trim(),
        "vertrag_vom": iso(contract_date),
        "klausel": input.klausel.trim(),
        "zusatz": input.zusatz.trim(),
        "anlagen": lines(&input.anlagen),
        "mieter": contract.tenant,
        "einheit": contract.unit,
        "objekt": contract.property,
        "absender": sender.context(),
        "letzte_aenderung": since.iso(),
    });

    let (new_base, note) = match kind {
        Kind::Graduated => graduated(
            &mut check,
            input,
            contract,
            &old,
            effective,
            since,
            &mut context,
        ),
        Kind::Index => index(
            &mut check,
            input,
            contract,
            &old,
            effective,
            since,
            date,
            &mut context,
        ),
        Kind::Comparable => comparable(
            &mut check,
            input,
            contract,
            &old,
            effective,
            since,
            receipt.unwrap_or(date),
            &mut context,
        ),
    };
    let Some(new_base) = new_base else {
        return finish(check, None);
    };

    if let Some(existing) = history
        .amounts
        .iter()
        .find(|amount| amount.from == effective)
        && existing.base != new_base
    {
        check.warn(format!(
            "Für {} ist in der Eingangskontrolle schon {} kalt hinterlegt. Hinterlegen ersetzt den Betrag.",
            effective.short_month(),
            euro(existing.base)
        ));
    }
    if kind != Kind::Graduated {
        let later: Vec<String> = history
            .amounts
            .iter()
            .filter(|amount| amount.from > effective)
            .map(|amount| format!("{}: {}", amount.from.short_month(), euro(amount.base)))
            .collect();
        if !later.is_empty() {
            check.warn(format!(
                "Danach sind schon weitere Sollmieten hinterlegt ({}). Sie bleiben unverändert.",
                later.join(", ")
            ));
        }
    }

    context["miete"] = json!({
        "alt": old.base,
        "neu": new_base,
        "erhoehung": new_base - old.base,
        "vorauszahlung": prepayment,
        "gesamt_alt": old.base + old.prepayment,
        "gesamt_neu": new_base + prepayment,
        "vorauszahlung_alt": old.prepayment,
    });
    check.fact("Kaltmiete neu", euro(new_base));
    check.fact(
        "Erhöhung",
        format!(
            "{} ({} %)",
            euro(new_base - old.base),
            crate::format::decimal(legal::percent_change(old.base, new_base))
        ),
    );
    check.fact(
        "Gesamtmiete neu",
        format!(
            "{} mit {} Vorauszahlung",
            euro(new_base + prepayment),
            euro(prepayment)
        ),
    );
    let draft = Draft {
        date,
        effective,
        old_base: old.base,
        new_base,
        prepayment,
        note,
        context,
    };
    finish(check, Some(draft))
}

fn finish(check: Check, draft: Option<Draft>) -> Outcome {
    let draft = if check.errors.is_empty() { draft } else { None };
    Outcome {
        errors: check.errors,
        warnings: check.warnings,
        facts: check.facts,
        draft,
    }
}

fn graduated(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    old: &legal::Amount,
    effective: Date,
    since: Date,
    context: &mut Value,
) -> (Option<i64>, String) {
    let history = &contract.history;
    let new = check.number(&input.neue_kaltmiete, "Neue Kaltmiete", true);
    if let Some(new) = new {
        if new == old.base {
            check.error("Die neue Kaltmiete ist dieselbe wie bisher.");
        } else if new < old.base {
            check.warn("Die neue Kaltmiete ist niedriger als die bisherige.");
        }
    }
    let months = since.months_until(effective);
    if months < 12 {
        check.warn(format!(
            "Bei einer Staffelmiete muss die Miete jeweils mindestens ein Jahr unverändert bleiben (§ 557a Abs. 2 BGB). \
             Seit {since} sind es erst {months} Monate. Steht die Staffel so im Vertrag?"
        ));
    }
    if !history.has_reason("graduated") {
        check.warn("In der Eingangskontrolle ist keine Sollmiete als Staffel vermerkt. Ist im Mietvertrag eine Staffelmiete vereinbart?");
    }
    let next = history
        .amounts
        .iter()
        .find(|amount| amount.from > effective && Some(amount.base) != new);
    context["staffel"] = json!({
        "naechste": next.map(|amount| json!({ "ab": amount.from.iso(), "kaltmiete": amount.base })),
    });
    (
        new,
        format!("Staffelmiete, Schreiben vom {}", context_date(context)),
    )
}

#[allow(clippy::too_many_arguments)]
fn index(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    old: &legal::Amount,
    effective: Date,
    since: Date,
    date: Date,
    context: &mut Value,
) -> (Option<i64>, String) {
    let old_index = check.number(&input.index_alt, "Indexwert bisher", true);
    let old_month = check.month(
        &input.index_alt_monat,
        "Monat des bisherigen Indexwerts",
        true,
    );
    let new_index = check.number(&input.index_neu, "Indexwert neu", true);
    let new_month = check.month(&input.index_neu_monat, "Monat des neuen Indexwerts", true);
    let basis = input.index_basis.trim();
    let basis = if basis.is_empty() { "2020" } else { basis };

    if contract.history.has_reason("graduated") {
        check.warn("In der Eingangskontrolle sind Staffeln vermerkt. Staffel- und Indexmiete schließen sich aus.");
    }
    let earliest = since.add_months(12);
    if earliest > effective {
        check.error(format!(
            "Bei einer Indexmiete muss die Miete jeweils mindestens ein Jahr unverändert bleiben (§ 557b Abs. 2 BGB). \
             Sie ist seit {since} unverändert, eine Anpassung gilt frühestens ab {earliest}."
        ));
    }
    let (Some(old_index), Some(old_month), Some(new_index), Some(new_month)) =
        (old_index, old_month, new_index, new_month)
    else {
        return (None, String::new());
    };
    if new_month <= old_month {
        check.error("Der neue Indexwert muss aus einem späteren Monat stammen als der bisherige.");
    }
    if new_index <= old_index {
        check.error(format!(
            "Der Index ist nicht gestiegen ({} → {}). Eine Erhöhung ist nicht möglich.",
            crate::format::decimal(old_index),
            crate::format::decimal(new_index)
        ));
        return (None, String::new());
    }
    if new_month < date.first_of_month().add_months(-3) {
        check.warn(format!(
            "Der neue Indexwert ist von {}. Üblich ist der zuletzt veröffentlichte Monat.",
            new_month.month_name()
        ));
    }
    let percent = legal::percent_change(old_index, new_index);
    let calculated = legal::indexed(old.base, old_index, new_index);
    check.fact(
        "Index",
        format!(
            "{} ({}) → {} ({}), +{} %",
            crate::format::decimal(old_index),
            old_month.short_month(),
            crate::format::decimal(new_index),
            new_month.short_month(),
            crate::format::decimal(percent)
        ),
    );
    check.fact("Kaltmiete nach Index", euro(calculated));
    let new = match check.number(&input.neue_kaltmiete, "Neue Kaltmiete", false) {
        Some(new) if new > calculated => {
            check.error(format!(
                "Die neue Kaltmiete darf höchstens {} betragen (Änderung des Index).",
                euro(calculated)
            ));
            None
        }
        Some(new) if new <= old.base => {
            check.error("Die neue Kaltmiete muss höher sein als die bisherige.");
            None
        }
        Some(new) => Some(new),
        None => Some(calculated),
    };
    context["index"] = json!({
        "basis": basis,
        "alt": old_index,
        "alt_monat": old_month.iso(),
        "neu": new_index,
        "neu_monat": new_month.iso(),
        "prozent": percent,
        "berechnet": calculated,
        "weniger": new.is_some_and(|new| new < calculated),
    });
    let note = format!(
        "Indexmiete: VPI {} {} → {} {} (+{} %), Schreiben vom {date}",
        old_month.short_month(),
        crate::format::decimal(old_index),
        new_month.short_month(),
        crate::format::decimal(new_index),
        crate::format::decimal(percent)
    );
    (new, note)
}

#[allow(clippy::too_many_arguments)]
fn comparable(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    old: &legal::Amount,
    effective: Date,
    since: Date,
    receipt: Date,
    context: &mut Value,
) -> (Option<i64>, String) {
    let history = &contract.history;
    let area = check.number(&input.flaeche, "Wohnfläche", true);
    let surcharge = match parse_amount(&input.zuschlag, false) {
        Ok(value) => value.unwrap_or(0),
        Err(message) => {
            check.error(format!("Unveränderter Teil: {message}."));
            0
        }
    };
    if surcharge >= old.base {
        check
            .error("Der unveränderte Teil (z. B. Stellplatz) muss kleiner sein als die Kaltmiete.");
    }
    if surcharge > 0 && input.zuschlag_text.trim().is_empty() {
        check.error("Wofür ist der unveränderte Teil der Miete (z. B. „Stellplatz“)?");
    }
    let apartment_old = old.base - surcharge;
    let new = check.number(&input.neue_kaltmiete, "Neue Kaltmiete der Wohnung", true);
    let comparable = check.number(
        &input.vergleichsmiete,
        "Ortsübliche Vergleichsmiete je m²",
        true,
    );
    let cap: i64 = match input.kappung.trim() {
        "15" => 15,
        "20" => 20,
        _ => {
            check.error("Kappungsgrenze: 15 oder 20 %.");
            20
        }
    };

    if history.has_reason("graduated") || history.has_reason("index") {
        check.warn("In der Eingangskontrolle sind Staffel- oder Indexmieten vermerkt. Solange eine davon vereinbart ist, ist eine Erhöhung auf die Vergleichsmiete ausgeschlossen (§ 557a Abs. 2, § 557b Abs. 2 BGB).");
    }
    // Sperrfristen
    let unchanged = since.add_months(15);
    if unchanged > effective {
        check.error(format!(
            "Die Miete muss zum Zeitpunkt der Erhöhung seit 15 Monaten unverändert sein (§ 558 Abs. 1 Satz 1 BGB). \
             Sie ist seit {since} unverändert, eine Erhöhung gilt also frühestens ab {unchanged}."
        ));
    }
    let year = since.add_months(12);
    if receipt < year {
        check.error(format!(
            "Das Verlangen darf frühestens ein Jahr nach der letzten Erhöhung zugehen (§ 558 Abs. 1 Satz 2 BGB), \
             also frühestens am {year}."
        ));
    }

    // Kappungsgrenze: Miete drei Jahre vor dem Wirksamwerden
    let three_years = effective.add_months(-36);
    let computed_base = history
        .at(three_years)
        .or(history.amounts.first())
        .map(|amount| amount.base - surcharge);
    let base = match check.number(&input.ausgangsmiete, "Ausgangsmiete vor drei Jahren", false) {
        Some(base) => Some(base),
        None => computed_base,
    };
    let limit = base.map(|base| legal::cap_limit(base, cap));
    if let (Some(base), Some(limit)) = (base, limit) {
        check.fact(
            "Kappungsgrenze",
            format!(
                "{} (Miete der Wohnung am {}: {} + {cap} %)",
                euro(limit),
                three_years.max(history.start),
                euro(base)
            ),
        );
    }
    if history.has_reason("modernization") && input.ausgangsmiete.trim().is_empty() {
        check.warn("Es gab eine Erhöhung nach Modernisierung. Sie bleibt bei der Kappungsgrenze außer Betracht: die Ausgangsmiete bitte von Hand prüfen.");
    }

    let comparable_total = match (comparable, area) {
        (Some(comparable), Some(area)) => Some(legal::for_area(comparable, area)),
        _ => None,
    };
    if let (Some(total), Some(area)) = (comparable_total, area) {
        check.fact(
            "Vergleichsmiete der Wohnung",
            format!("{} ({} m²)", euro(total), crate::format::decimal(area)),
        );
    }
    if let Some(new) = new {
        if new <= apartment_old {
            check.error(format!(
                "Die neue Kaltmiete der Wohnung muss höher sein als bisher ({}).",
                euro(apartment_old)
            ));
        }
        if let Some(total) = comparable_total
            && new > total
        {
            check.error(format!(
                "Die neue Miete übersteigt die ortsübliche Vergleichsmiete von {}.",
                euro(total)
            ));
        }
        if let Some(limit) = limit
            && new > limit
        {
            check.error(format!(
                "Die neue Miete übersteigt die Kappungsgrenze von {} (§ 558 Abs. 3 BGB).",
                euro(limit)
            ));
        }
    }

    // Begründung (§ 558a BGB)
    let reasoning = input.begruendung.trim();
    let (low, high) = (
        check.number(&input.spanne_von, "Spanne von", false),
        check.number(&input.spanne_bis, "Spanne bis", false),
    );
    let homes = lines(&input.wohnungen);
    let mut appraisal_date = None;
    let mut database_date = None;
    match reasoning {
        "mietspiegel" => {
            check.text(&input.mietspiegel, "Name des Mietspiegels");
            if let (Some(low), Some(high)) = (low, high)
                && low > high
            {
                check.error("Die Spanne des Mietspiegels ist verdreht.");
            }
            if let (Some(high), Some(comparable)) = (high, comparable)
                && comparable > high
            {
                check.error("Die Vergleichsmiete liegt über der Spanne des Mietspiegels.");
            }
        }
        "wohnungen" => {
            if homes.len() < 3 {
                check.error("Mindestens drei vergleichbare Wohnungen angeben, eine je Zeile (§ 558a Abs. 2 Nr. 4 BGB).");
            }
        }
        "gutachten" => {
            check.text(&input.gutachter, "Sachverständiger");
            appraisal_date = check.date(&input.gutachten_vom, "Gutachten vom", true);
        }
        "datenbank" => {
            check.text(&input.datenbank, "Name der Mietdatenbank");
            database_date = check.date(&input.auskunft_vom, "Auskunft vom", true);
        }
        _ => check.error("Begründung fehlt."),
    }

    let deadline = legal::consent_deadline(receipt);
    check.fact("Zustimmung bis", deadline.to_string());
    let (Some(new), Some(area), Some(comparable)) = (new, area, comparable) else {
        return (None, String::new());
    };
    let new_total = new + surcharge;
    context["vergleich"] = json!({
        "flaeche": area,
        "zuschlag": surcharge,
        "zuschlag_text": input.zuschlag_text.trim(),
        "wohnung_alt": apartment_old,
        "wohnung_neu": new,
        "m2_alt": legal::per_square_metre(apartment_old, area),
        "m2_neu": legal::per_square_metre(new, area),
        "vergleichsmiete": comparable,
        "vergleichsmiete_gesamt": comparable_total,
        "kappung": cap,
        "ausgangsmiete": base,
        "kappungsgrenze": limit,
        "drei_jahre_vorher": three_years.max(history.start).iso(),
        "zustimmung_bis": deadline.iso(),
        "begruendung": reasoning,
        "mietspiegel": {
            "name": input.mietspiegel.trim(),
            "qualifiziert": input.mietspiegel_qualifiziert == "ja",
            "einordnung": input.einordnung.trim(),
            "von": low,
            "bis": high,
            "erlaeuterung": input.erlaeuterung.trim(),
        },
        "wohnungen": homes,
        "gutachter": input.gutachter.trim(),
        "gutachten_vom": iso(appraisal_date),
        "datenbank": input.datenbank.trim(),
        "auskunft_vom": iso(database_date),
        "qualifizierter_mietspiegel": input.qualifizierter_mietspiegel.trim(),
    });
    let note = format!(
        "Mieterhöhungsverlangen vom {}, Zustimmung bis {deadline}",
        context_date(context)
    );
    (Some(new_total), note)
}

fn context_date(context: &Value) -> String {
    context["datum"]
        .as_str()
        .and_then(Date::parse)
        .map(|date| date.to_string())
        .unwrap_or_default()
}

/// Beispieldaten zum Prüfen von Vorlagen und für die Tests
pub mod sample {
    use super::*;
    use crate::legal::{Amount, History};

    pub fn contract() -> Contract {
        let d = |text| Date::parse(text).unwrap();
        let amount = |from, base, prepayment, reason: &str| Amount {
            from: d(from),
            base,
            prepayment,
            reason: reason.into(),
        };
        Contract {
            id: 1,
            tenant: "Erika & Max Mustermann".into(),
            unit: "WE 2".into(),
            unit_kind: "apartment".into(),
            location: "1. OG links".into(),
            property: "Musterstraße 1".into(),
            street: "Musterstraße 1".into(),
            postal_code: "12345".into(),
            city: "Musterstadt".into(),
            area: Some(7_250),
            history: History {
                start: d("2022-01-01"),
                end: None,
                amounts: vec![
                    amount("2022-01-01", 65_000, 18_000, "contract"),
                    amount("2023-06-01", 68_000, 18_000, "contract"),
                    amount("2024-07-01", 68_000, 20_000, "prepayment"),
                    amount("2027-06-01", 72_000, 20_000, "contract"),
                ],
            },
            today: d("2026-12-16"),
        }
    }

    pub fn sender() -> Sender {
        Sender {
            name: "Vera Vermieterin".into(),
            street: "Hauptstraße 5".into(),
            postal_code: "54321".into(),
            city: "Beispielstadt".into(),
            phone: "0123 456789".into(),
            email: "vermieterin@example.org".into(),
            iban: "DE02 1203 0000 0000 2020 51".into(),
            bank: "Beispielbank".into(),
            signature: String::new(),
            plural: false,
        }
    }

    pub fn input(kind: Kind) -> Input {
        let contract = contract();
        let mut input = Input::prefill(kind, &contract, None, None);
        input.vertrag_vom = "2021-11-20".into();
        input.klausel = "§ 4".into();
        input.anlagen = "Auszug aus dem Mietspiegel".into();
        match kind {
            Kind::Graduated => {}
            Kind::Index => {
                input.index_alt = "117,4".into();
                input.index_alt_monat = "2023-03".into();
                input.index_neu = "123,6".into();
                input.index_neu_monat = "2026-11".into();
            }
            Kind::Comparable => {
                input.zuschlag = "40".into();
                input.zuschlag_text = "den Stellplatz".into();
                input.neue_kaltmiete = "700".into();
                input.vergleichsmiete = "9,80".into();
                input.mietspiegel = "Mietspiegel der Stadt Musterstadt 2025".into();
                input.mietspiegel_qualifiziert = "ja".into();
                input.einordnung = "Baujahr 1960–1977, mittlere Lage, Feld C4".into();
                input.spanne_von = "8,40".into();
                input.spanne_bis = "10,60".into();
                input.erlaeuterung =
                    "Zuschlag für die Einbauküche und das modernisierte Bad.".into();
            }
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: Kind, change: impl FnOnce(&mut Input)) -> Outcome {
        let mut input = sample::input(kind);
        change(&mut input);
        evaluate(kind, &input, &sample::contract(), &sample::sender())
    }

    #[test]
    fn graduated_uses_next_step() {
        let outcome = run(Kind::Graduated, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.effective.iso(), "2027-06-01");
        assert_eq!(
            (draft.old_base, draft.new_base, draft.prepayment),
            (68_000, 72_000, 20_000)
        );
    }

    #[test]
    fn index_waits_and_calculates() {
        let outcome = run(Kind::Index, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        // Zugang 19.12.2026 → ab 01.02.2027; 680 × 123,6 / 117,4 = 715,91
        assert_eq!(draft.effective.iso(), "2027-02-01");
        assert_eq!(draft.new_base, 71_591);
        let outcome = run(Kind::Index, |input| input.ab = "2027-01".into());
        assert!(outcome.errors[0].contains("frühestens ab 01.02.2027"));
        let outcome = run(Kind::Index, |input| input.index_neu = "117,0".into());
        assert!(outcome.errors[0].contains("nicht gestiegen"));
    }

    #[test]
    fn comparable_checks_limits() {
        let outcome = run(Kind::Comparable, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        // Zugang 19.12.2026 → ab 01.03.2027, Wohnung 640 → 700 plus 40 Stellplatz
        assert_eq!(draft.effective.iso(), "2027-03-01");
        assert_eq!((draft.old_base, draft.new_base), (68_000, 74_000));
        assert_eq!(draft.context["vergleich"]["zustimmung_bis"], "2027-02-28");
        // Kappungsgrenze: 03/2024 galten 680 €, Wohnung 640 € + 20 % = 768 €
        assert_eq!(draft.context["vergleich"]["kappungsgrenze"], 76_800);
        // Über der Vergleichsmiete: 9,80 × 72,5 = 710,50
        let outcome = run(Kind::Comparable, |input| {
            input.neue_kaltmiete = "720".into()
        });
        assert!(
            outcome
                .errors
                .iter()
                .any(|e| e.contains("Vergleichsmiete von 710,50"))
        );
        // Kappung 15 % mit Ausgangsmiete 600 → höchstens 690
        let outcome = run(Kind::Comparable, |input| {
            input.kappung = "15".into();
            input.ausgangsmiete = "600".into();
        });
        assert!(
            outcome
                .errors
                .iter()
                .any(|e| e.contains("Kappungsgrenze von 690,00"))
        );
        // Zu früh: letzte Erhöhung 06/2023 + 15 Monate passt, aber ein Zugang vor 06/2024 nicht
        let outcome = run(Kind::Comparable, |input| {
            input.datum = "2024-05-20".into();
            input.zugang = "2024-05-22".into();
        });
        assert!(
            outcome
                .errors
                .iter()
                .any(|e| e.contains("ein Jahr nach der letzten"))
        );
        assert!(outcome.errors.iter().any(|e| e.contains("15 Monaten")));
    }

    #[test]
    fn builtin_templates_render() {
        let templates = crate::tex::Templates::new(std::path::PathBuf::from("/nicht/vorhanden"));
        for kind in Kind::ALL {
            let draft = run(kind, |_| {}).draft.unwrap();
            let tex = templates
                .render(kind.template(), &draft.context, None)
                .unwrap_or_else(|error| panic!("{}: {error}", kind.template()));
            assert!(tex.contains(r"\begin{letter}"));
            assert!(tex.contains(r"Erika \& Max Mustermann"));
        }
    }
}
