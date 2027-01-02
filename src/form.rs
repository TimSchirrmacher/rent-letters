//! Eingaben für ein Schreiben, ihre Prüfung nach den Regeln des BGB und die Daten für die Vorlage.

use common::tone::Tone;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    components::Component,
    contract::{Contract, Sender},
    date::Date,
    deposit::{self, Deduction},
    format::{PERCENT, euro, parse_amount, parse_percent},
    legal::{self, Charge, History, LimitedIndex, Part},
    modernization::{self, Calculation, Cap, Costs, Earlier, Heating},
    overdue::{self, Arrears},
    rent::{self, Rent, carried_parts},
    steps::{self, Step},
    vpi::Vpi,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Erinnerung an die nächste Stufe einer vereinbarten Staffelmiete
    Graduated,
    /// Anpassung einer vereinbarten Indexmiete
    Index,
    /// Erhöhung bis zur ortsüblichen Vergleichsmiete
    Comparable,
    /// Vereinbarung einer Staffelmiete, z. B. statt eines normalen Mietvertrags
    GraduatedAgreement,
    /// Vereinbarung einer Indexmiete
    IndexAgreement,
    /// Mieterhöhung nach Modernisierung (§§ 559, 559b BGB)
    Modernization,
    /// Freies Schreiben an den Mieter mit eigenem Betreff und Text, ohne Miete
    Free,
    /// Zahlungserinnerung oder Mahnung zu offenen Mieten, siehe overdue.rs
    Reminder,
    /// Abrechnung der Kaution nach dem Auszug, siehe deposit.rs
    Deposit,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Graduated,
        Kind::Index,
        Kind::Comparable,
        Kind::Modernization,
        Kind::GraduatedAgreement,
        Kind::IndexAgreement,
        Kind::Free,
        Kind::Reminder,
        Kind::Deposit,
    ];

    /// Aus der Adresse: staffel, index, vergleich, staffelvereinbarung, indexvereinbarung, frei
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == slug)
    }

    /// Aus der Datenbank
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Graduated => "staffel",
            Self::Index => "index",
            Self::Comparable => "vergleich",
            Self::GraduatedAgreement => "staffelvereinbarung",
            Self::IndexAgreement => "indexvereinbarung",
            Self::Modernization => "modernisierung",
            Self::Free => "frei",
            Self::Reminder => "mahnung",
            Self::Deposit => "kaution",
        }
    }

    /// Art in rent_letters.letters
    pub fn code(self) -> &'static str {
        match self {
            Self::Graduated => "graduated",
            Self::Index => "index",
            Self::Comparable => "comparable",
            Self::GraduatedAgreement => "graduated_agreement",
            Self::IndexAgreement => "index_agreement",
            Self::Modernization => "modernization",
            Self::Free => "free",
            Self::Reminder => "reminder",
            Self::Deposit => "deposit",
        }
    }

    /// Anlass der Sollmiete in rent_check.amounts
    pub fn reason(self) -> &'static str {
        match self {
            Self::Graduated | Self::GraduatedAgreement => "graduated",
            Self::Index | Self::IndexAgreement => "index",
            Self::Comparable => "comparable",
            Self::Modernization => "modernization",
            // Trägt nichts ein
            Self::Free | Self::Reminder | Self::Deposit => "other",
        }
    }

    /// Ob die Art zur Vertragsart (standard, graduated, index) passt: bei einer Staffelmiete nur
    /// die Erinnerung an die nächste Stufe, bei einer Indexmiete nur die Anpassung, sonst die
    /// Vergleichsmiete, die Modernisierung und die Vereinbarungen einer Staffel- oder Indexmiete.
    /// Ein Schreiben ohne neue Miete geht immer.
    pub fn allowed(self, term_kind: &str) -> bool {
        if !self.has_rent() {
            return true;
        }
        match term_kind {
            // Während einer Staffelmiete ist die Modernisierungsumlage ausgeschlossen
            // (§ 557a Abs. 2 BGB). Bei einer Indexmiete ginge sie nur für gesetzlich
            // vorgeschriebene Maßnahmen (§ 557b Abs. 2 Satz 2 BGB), wird aber bewusst nicht
            // angeboten.
            "graduated" => self == Self::Graduated,
            "index" => self == Self::Index,
            _ => matches!(
                self,
                Self::Comparable
                    | Self::Modernization
                    | Self::GraduatedAgreement
                    | Self::IndexAgreement
            ),
        }
    }

    /// Alle Arten mit Adresse, Bezeichnung und ob sie zur Vertragsart passen. Die Modernisierung
    /// fehlt bei einer Staffel- oder Indexmiete ganz, statt nur ausgegraut zu sein.
    pub fn choices(term_kind: &str) -> Vec<(&'static str, &'static str, bool)> {
        Self::ALL
            .iter()
            .map(|kind| (*kind, kind.allowed(term_kind)))
            .filter(|(kind, allowed)| *allowed || *kind != Self::Modernization)
            .map(|(kind, allowed)| (kind.slug(), kind.label(), allowed))
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Graduated => "Staffel-Erinnerung",
            Self::Index => "Indexmiete",
            Self::Comparable => "Vergleichsmiete",
            Self::GraduatedAgreement => "Staffelvereinbarung",
            Self::IndexAgreement => "Indexvereinbarung",
            Self::Modernization => "Modernisierung",
            Self::Free => "Freies Schreiben",
            Self::Reminder => "Zahlungserinnerung",
            Self::Deposit => "Kautionsabrechnung",
        }
    }

    /// Vorlage in der Sprache: "index.tex" oder englisch "index.en.tex"
    pub fn template_in(self, language: &str) -> String {
        if language == "en" {
            self.template().replace(".tex", ".en.tex")
        } else {
            self.template().to_owned()
        }
    }

    pub fn template(self) -> &'static str {
        match self {
            Self::Graduated => "staffel.tex",
            Self::Index => "index.tex",
            Self::Comparable => "vergleich.tex",
            Self::GraduatedAgreement => "staffelvereinbarung.tex",
            Self::IndexAgreement => "indexvereinbarung.tex",
            Self::Modernization => "modernisierung.tex",
            Self::Free => "frei.tex",
            Self::Reminder => "mahnung.tex",
            Self::Deposit => "kaution.tex",
        }
    }

    /// Vereinbarung mit dem Mieter statt einseitiger Erklärung
    pub fn is_agreement(self) -> bool {
        matches!(self, Self::GraduatedAgreement | Self::IndexAgreement)
    }

    /// Mit der Zusammensetzung der Miete im Formular: alles zu Staffel- und Indexmiete
    pub fn has_composition(self) -> bool {
        matches!(
            self,
            Self::Graduated | Self::Index | Self::GraduatedAgreement | Self::IndexAgreement
        )
    }

    /// Die Fristen hängen am Zugang beim Mieter
    pub fn needs_receipt(self) -> bool {
        matches!(self, Self::Index | Self::Comparable | Self::Modernization)
    }

    /// Ob „Hinterlegen“ etwas in die Eingangskontrolle einträgt: nicht bei der Erinnerung an
    /// eine Stufe, die schon dort steht, und nicht ohne neue Miete
    pub fn records(self) -> bool {
        self != Self::Graduated && self.has_rent()
    }

    /// Mit neuer Miete: alle außer freiem Schreiben, Zahlungserinnerung und Kautionsabrechnung
    pub fn has_rent(self) -> bool {
        !matches!(self, Self::Free | Self::Reminder | Self::Deposit)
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
    // Staffelvereinbarung
    pub stufen: Vec<Step>,
    /// Bis 0.22: eine Stufe je Zeile als Text, „2027-03 850,00“. Beim Laden in `stufen`
    /// übernommen ([`Input::from_json`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub staffeln: String,
    /// Letzter Monat der Staffelmiete, leer = mit der letzten Stufe
    pub laufzeit_bis: String,
    // Zusammensetzung der Miete bei Staffel- und Indexmiete, siehe rent.rs
    /// "ja", wenn die folgenden Felder belegt sind. Leer bei Schreiben bis 0.22, dann gelten
    /// die Werte der Eingangskontrolle ([`Input::fill_composition`]).
    pub zusammensetzung: String,
    /// Nur bei Vereinbarungen eine Eingabe, sonst der Rest der Nettokaltmiete
    pub grundmiete: String,
    /// Vorauszahlung ohne die Komponenten, nur bei Vereinbarungen eine Eingabe
    pub vorauszahlung: String,
    pub komponenten: Vec<Component>,
    /// "ja": Die Vereinbarung ändert die Vorauszahlung, Hinterlegen trägt sie ein. Setzt der
    /// Server beim Erzeugen.
    pub vorauszahlung_neu: String,
    // Vergleichsmiete
    pub flaeche: String,
    pub zuschlag: String,
    pub zuschlag_text: String,
    pub vergleichsmiete: String,
    pub kappung: String,
    pub ausgangsmiete: String,
    pub begruendung: String,
    /// Vergleichsmiete: Erhöhung der Wohnung in Prozent, leer = höchstens möglich
    #[serde(default)]
    pub prozent: String,
    /// Sprache des Schreibens: "de" oder "en", leer = de
    #[serde(default)]
    pub sprache: String,
    /// Ansprache: "sie", "du" oder "ihr", leer = sie
    #[serde(default)]
    pub ansprache: String,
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
    // Modernisierung
    /// Durchgeführte Maßnahmen, eine je Zeile
    pub mod_massnahmen: String,
    /// Abschluss der Maßnahmen, Datum
    pub mod_abschluss: String,
    /// Aufgewendete Kosten insgesamt
    pub mod_kosten: String,
    /// Davon Kosten, die für Erhaltungsmaßnahmen erforderlich gewesen wären
    pub mod_instandhaltung: String,
    /// Kürzungsbeträge aus Drittmitteln wie Zuschüssen oder zinsverbilligten Darlehen
    pub mod_drittmittel: String,
    /// Wohnfläche aller Wohnungen, auf die sich die Kosten verteilen; leer = nur diese Wohnung
    pub mod_flaeche_gesamt: String,
    /// "ja", wenn die Modernisierung nach § 555c BGB angekündigt wurde
    pub mod_angekuendigt: String,
    /// Zugang der Ankündigung, Datum. Von ihm hängt die Grenze nach § 559c BGB ab.
    pub mod_angekuendigt_am: String,
    /// Angekündigte Erhöhung je Monat, optional
    pub mod_angekuendigt_betrag: String,
    /// Gewünschte Erhöhung je Monat, leer = höchstens mögliche
    pub mod_erhoehung: String,
    /// "ja": vereinfachtes Verfahren nach § 559c BGB
    pub mod_vereinfacht: String,
    /// Heizungstausch: "foerderung" nach § 559e BGB, "ohne" nach § 559 BGB, leer = andere
    /// Maßnahme. Leer auch bei Schreiben bis 0.23.
    pub mod_heizung: String,
    /// § 559e: davon Kosten einer Heizung mit Gas, Heizöl oder Flüssiggas
    pub mod_fossil: String,
    /// "ja": Wärmepumpe ohne Nachweis der Jahresarbeitszahl, halbe Kosten (§ 559f BGB)
    pub mod_wp_ohne_nachweis: String,
    /// "ja", wenn die Ankündigung das vereinfachte Verfahren nennt (§ 559c Abs. 5 BGB)
    pub mod_ankuendigung_vereinfacht: String,
    /// § 559c Abs. 2: in fünf Jahren geltend gemachte Kosten ohne Schreiben hier
    pub mod_frueher: String,
    /// Ausnahme von der Sperre nach § 559c Abs. 4 BGB: "pflicht" oder "weg"
    pub mod_ausnahme: String,
    // Freies Schreiben
    /// Ort vor dem Datum, leer = Ort des Absenders
    pub ort: String,
    pub betreff: String,
    /// Text des Schreibens: Leerzeilen trennen Absätze, Zeilen mit „- “ sind eine Aufzählung
    pub freitext: String,
    /// Grußformel, leer = „Mit freundlichen Grüßen“
    pub gruss: String,
    // Zahlungserinnerung, die offenen Monate stehen in `stufen`
    /// "erinnerung", "mahnung" oder "letzte"
    pub mahn_stufe: String,
    /// Zahlungsfrist, Datum
    pub mahn_frist: String,
    /// Datum des früheren Schreibens zu demselben Rückstand, optional
    pub mahn_bezug: String,
    /// Offener Betrag außer den Monatsmieten und wofür
    pub mahn_weiteres: String,
    pub mahn_weiteres_betrag: String,
    /// "ja": mit Verzugszinsen
    pub mahn_zinsen: String,
    // Kautionsabrechnung
    /// "money", "pledge" oder "guarantee"
    pub kaution_art: String,
    pub kaution_betrag: String,
    pub kaution_zinsen: String,
    pub kaution_abzuege: Vec<Deduction>,
    /// Vorläufig einbehaltener Betrag und wofür, leer = Betriebskosten
    pub kaution_einbehalt: String,
    pub kaution_einbehalt_grund: String,
    /// Konto des Mieters für die Auszahlung
    pub kaution_iban: String,
    /// Rückgabe der Wohnung und Frist für eine Nachzahlung, Datum
    pub kaution_rueckgabe: String,
    pub kaution_frist: String,
}

impl Input {
    /// Gespeicherte Eingaben; der frühere Text mit den Stufen einer Staffel wird zu Zeilen
    pub fn from_json(value: Value) -> Self {
        let mut input: Self = serde_json::from_value(value).unwrap_or_default();
        if input.stufen.is_empty() {
            input.stufen = steps::from_lines(&input.staffeln);
        }
        input.staffeln.clear();
        input
    }

    /// Daten und Monate aus den Eingabefeldern mit Kalender (TT.MM.JJJJ, MM/JJJJ) wie bisher
    /// gespeichert als JJJJ-MM-TT und JJJJ-MM. Was sich nicht lesen lässt, bleibt für die
    /// Fehlermeldung stehen.
    pub fn normalize_dates(&mut self) {
        for field in [
            &mut self.datum,
            &mut self.zugang,
            &mut self.vertrag_vom,
            &mut self.gutachten_vom,
            &mut self.auskunft_vom,
            &mut self.mod_abschluss,
            &mut self.mahn_frist,
            &mut self.mahn_bezug,
            &mut self.kaution_rueckgabe,
            &mut self.kaution_frist,
        ] {
            if let Some(date) = Date::parse(field) {
                *field = date.iso();
            }
        }
        for field in [
            &mut self.ab,
            &mut self.index_alt_monat,
            &mut self.index_neu_monat,
            &mut self.laufzeit_bis,
        ] {
            if let Some(month) = Date::parse_month(field) {
                *field = month.iso_month();
            }
        }
    }

    pub fn record(&self) -> bool {
        self.hinterlegen == "ja"
    }

    /// "de" oder "en"
    pub fn language(&self) -> &'static str {
        if self.sprache.trim() == "en" {
            "en"
        } else {
            "de"
        }
    }

    pub fn tone(&self) -> Tone {
        Tone::parse(&self.ansprache)
    }

    /// Passt vorgeschlagene Anrede und Grußformel an, wenn im Formular Sprache oder Ansprache
    /// gewechselt haben. Selbst geschriebene bleiben.
    pub fn follow_tone(&mut self, contract: &Contract) {
        if let Some(greeting) = self.tone().adjusted_greeting(
            &self.anrede,
            &contract.addressees,
            &contract.tenant,
            self.language(),
        ) {
            self.anrede = greeting;
            // Das Schreiben war bis eben persönlich, dann war es auch der Gruß
            let personal = ["de", "en"].map(|language| Tone::Single.closing(language));
            if !self.tone().is_personal() && personal.contains(&self.gruss.trim()) {
                self.gruss = self.tone().closing(self.language()).into();
            }
        }
        if !self.gruss.trim().is_empty() {
            self.gruss = closing(self);
        }
    }

    /// Vorschlag für ein neues Schreiben: aus dem letzten Schreiben zum selben Mietverhältnis,
    /// sonst aus Mietverhältnis und Stammdaten. `last_same_kind` ist das letzte Schreiben der
    /// Art, bei einer Indexmiete auch eine Indexvereinbarung.
    pub fn prefill(
        kind: Kind,
        contract: &Contract,
        last: Option<&Input>,
        last_same_kind: Option<(Kind, &Input)>,
    ) -> Self {
        let today = contract.today;
        let month = today.first_of_month();
        let mut input = Self {
            empfaenger: contract.recipient(),
            anrede: contract.greeting(contract.tone(), &contract.language),
            mietsache: contract.description_in(&contract.language),
            sprache: contract.language.clone(),
            ansprache: contract.tone().code().into(),
            datum: today.iso(),
            zugang: today.add_days(3).iso(),
            // Eine Vereinbarung gilt erst mit der Unterschrift des Mieters
            hinterlegen: if kind.is_agreement() || !kind.records() {
                String::new()
            } else {
                "ja".into()
            },
            index_basis: "2020".into(),
            kappung: "20".into(),
            // Standard: drei Vergleichswohnungen, auch aus dem eigenen Bestand
            begruendung: "wohnungen".into(),
            flaeche: contract
                .area
                .map(crate::format::amount_input)
                .unwrap_or_default(),
            ..Self::default()
        };
        if let Some(last) = last {
            input.empfaenger.clone_from(&last.empfaenger);
            // Anrede und Mietsache sind sprachabhängig
            if last.language() == input.language() && !is_generic_greeting(&last.anrede) {
                // Eine selbst geschriebene Anrede bleibt, die allgemeine nicht und auch keine aus
                // einer anderen Ansprache
                if last.tone() == input.tone() {
                    input.anrede.clone_from(&last.anrede);
                }
                // Ein freies Schreiben kann ohne Mietsache sein
                if !last.mietsache.trim().is_empty() {
                    input.mietsache.clone_from(&last.mietsache);
                }
            }
            input.vertrag_vom.clone_from(&last.vertrag_vom);
        }
        if let Some((last_kind, last)) = last_same_kind {
            input.klausel.clone_from(&last.klausel);
            match kind {
                Kind::Index if last_kind == Kind::IndexAgreement => {
                    input.index_basis.clone_from(&last.index_basis);
                    input.index_alt.clone_from(&last.index_alt);
                    input.index_alt_monat.clone_from(&last.index_alt_monat);
                }
                Kind::Index => {
                    input.index_basis.clone_from(&last.index_basis);
                    input.index_alt.clone_from(&last.index_neu);
                    input.index_alt_monat.clone_from(&last.index_neu_monat);
                }
                Kind::Comparable => {
                    let keep = Self {
                        empfaenger: input.empfaenger.clone(),
                        anrede: input.anrede.clone(),
                        sprache: input.sprache.clone(),
                        ansprache: input.ansprache.clone(),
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
                Kind::Graduated
                | Kind::GraduatedAgreement
                | Kind::IndexAgreement
                | Kind::Modernization
                | Kind::Free
                | Kind::Reminder
                | Kind::Deposit => {}
            }
        }
        // Die Zusammensetzung kommt unten aus der Eingangskontrolle
        input.zusammensetzung.clear();
        // Stammdaten des Mietverhältnisses gehen dem letzten Schreiben vor
        if !contract.lease_date.is_empty() {
            input.vertrag_vom.clone_from(&contract.lease_date);
        }
        if !contract.clause.is_empty() && matches!(kind, Kind::Graduated | Kind::Index) {
            input.klausel.clone_from(&contract.clause);
        }
        if let Some(reduced) = contract.reduced_cap {
            input.kappung = if reduced { "15" } else { "20" }.into();
        }
        match kind {
            Kind::Graduated => {
                // Nächste hinterlegte Änderung der Kaltmiete, am liebsten eine Staffel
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
                } else if let Some((from, base, _)) = graduated_steps(contract).last() {
                    // Keine künftige: die letzte Erhöhung
                    input.ab = from.iso_month();
                    input.neue_kaltmiete = crate::format::amount_input(*base);
                }
            }
            Kind::Comparable => {
                // Komponenten wie Stellplatz oder Küche bleiben unverändert
                if let Some(current) = contract.history.at(month)
                    && !current.parts.is_empty()
                {
                    let names: Vec<String> =
                        current.parts.iter().map(|part| part.name.clone()).collect();
                    input.zuschlag = crate::format::amount_input(current.parts_total());
                    input.zuschlag_text = crate::contract::join_in(&names, &contract.language);
                }
            }
            Kind::GraduatedAgreement => {
                // Drei Stufen im Jahresabstand, frühestens ein Jahr nach der letzten Änderung
                let since = contract.history.unchanged_since(month.add_months(1));
                let first = month.add_months(2).max(since.add_months(12));
                input.stufen = (0..3)
                    .map(|year| Step::new(&first.add_months(12 * year).iso_month(), ""))
                    .collect();
            }
            Kind::Modernization => {
                input.mod_angekuendigt = "ja".into();
            }
            Kind::Free => {
                input.gruss = input.tone().closing(&contract.language).into();
            }
            Kind::Reminder => overdue::prefill(&mut input, contract),
            Kind::Deposit => deposit::prefill(&mut input, contract),
            Kind::IndexAgreement => {
                input.ab = month.add_months(1).iso_month();
                // Ausgangswert: der zuletzt veröffentlichte Monat
                if let Some(vpi) = &contract.vpi
                    && let Some((latest, value)) = vpi.latest()
                {
                    input.index_basis = vpi.base_year.to_string();
                    input.index_alt_monat = latest.iso_month();
                    input.index_alt = crate::format::decimal(value);
                }
            }
            Kind::Index => {
                // Bezug: der Indexmonat der Sollmiete in der Eingangskontrolle, sonst der aus
                // dem letzten Schreiben. Die Werte kommen aus der amtlichen Reihe.
                if let Some((_, reference)) = contract.history.index_reference() {
                    input.index_alt_monat = reference.iso_month();
                }
                if let Some(vpi) = &contract.vpi {
                    input.index_basis = vpi.base_year.to_string();
                    input.index_alt = Date::parse_month(&input.index_alt_monat)
                        .and_then(|reference| vpi.get(reference))
                        .map(crate::format::decimal)
                        .unwrap_or_default();
                    if let Some((latest, value)) = vpi.latest() {
                        input.index_neu_monat = latest.iso_month();
                        input.index_neu = crate::format::decimal(value);
                    }
                }
            }
        }
        input.fill_composition(kind, contract);
        input
    }
}

/// Die Grußformel des freien Schreibens: Eine eigene bleibt, die übliche folgt Sprache und
/// Ansprache
fn closing(input: &Input) -> String {
    let text = input.gruss.trim();
    let usual = |tone: Tone, language: &str| text == tone.closing(language);
    // „Viele Grüße“ geht auch mit „Sie“
    let other_language = if input.language() == "en" { "de" } else { "en" };
    if text.is_empty()
        || usual(Tone::Formal, "de")
        || usual(Tone::Formal, "en")
        || usual(Tone::Single, other_language)
    {
        input.tone().closing(input.language()).to_owned()
    } else {
        text.to_owned()
    }
}

/// „Sehr geehrte Damen und Herren,“ und „Dear Sir or Madam,“
fn is_generic_greeting(text: &str) -> bool {
    matches!(
        text.trim(),
        "Sehr geehrte Damen und Herren," | "Dear Sir or Madam,"
    )
}

/// Ergebnis der Prüfung
#[derive(Default)]
pub struct Outcome {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Berechnete Werte für die Anzeige
    pub facts: Vec<(String, String)>,
    /// Zusammensetzung der Miete: Bezeichnung, bisher, neu
    pub composition: Vec<(String, String, String)>,
    /// Vergleichsmiete: berechnete Grenzen für das Formular
    pub limits: Option<Limits>,
    pub draft: Option<Draft>,
}

/// Grenzen einer Erhöhung auf die Vergleichsmiete, als Text für das Formular
#[derive(Debug, Default)]
pub struct Limits {
    /// Vergleichsmiete der Wohnung, z. B. „710,50 € (9,80 € je m² × 72,5 m²)“
    pub comparable: String,
    /// Kappungsgrenze mit Herleitung
    pub cap: String,
    /// Höchstens möglich, z. B. „710,50 € (+11,02 %)“
    pub max: String,
    /// Höchster Prozentsatz, abgerundet, z. B. „11,01“
    pub max_percent: String,
    /// Neue Kaltmiete der Wohnung und Erhöhung, z. B. „700,00 € (+9,38 %)“
    pub new: String,
}

/// Alles für das Erzeugen eines Schreibens
pub struct Draft {
    pub date: Date,
    pub effective: Date,
    pub old_base: i64,
    pub new_base: i64,
    pub prepayment: i64,
    /// Die Vereinbarung ändert die Vorauszahlung
    pub prepayment_changed: bool,
    /// Vermerk zur Sollmiete in der Eingangskontrolle
    pub note: String,
    /// Daten für die Vorlage
    pub context: Value,
}

pub(crate) struct Check {
    pub(crate) errors: Vec<String>,
    warnings: Vec<String>,
    facts: Vec<(String, String)>,
    composition: Vec<(String, String, String)>,
    limits: Option<Limits>,
}

impl Check {
    pub(crate) fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    pub(crate) fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    pub(crate) fn fact(&mut self, label: &str, value: impl Into<String>) {
        self.facts.push((label.to_owned(), value.into()));
    }

    pub(crate) fn date(&mut self, value: &str, label: &str, required: bool) -> Option<Date> {
        if value.trim().is_empty() {
            if required {
                self.error(format!("{label} fehlt."));
            }
            return None;
        }
        let date = Date::parse(value);
        if date.is_none() {
            self.error(format!(
                "{label}: „{}“ ist kein gültiges Datum (TT.MM.JJJJ).",
                value.trim()
            ));
        }
        date
    }

    pub(crate) fn month(&mut self, value: &str, label: &str, required: bool) -> Option<Date> {
        if value.trim().is_empty() {
            if required {
                self.error(format!("{label} fehlt."));
            }
            return None;
        }
        let month = Date::parse_month(value);
        if month.is_none() {
            self.error(format!(
                "{label}: „{}“ ist kein gültiger Monat (MM/JJJJ).",
                value.trim()
            ));
        }
        month
    }

    /// Betrag oder Dezimalzahl in Hundertsteln, größer als 0
    pub(crate) fn number(&mut self, value: &str, label: &str, required: bool) -> Option<i64> {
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

    /// Prozentsatz in Einheiten von [`PERCENT`]
    pub(crate) fn percent(&mut self, value: &str, label: &str) -> Option<i64> {
        match parse_percent(value) {
            Ok(Some(0)) => {
                self.error(format!("{label} muss größer als 0 sein."));
                None
            }
            Ok(percent) => percent,
            Err(message) => {
                self.error(format!("{label}: {message}."));
                None
            }
        }
    }

    pub(crate) fn text(&mut self, value: &str, label: &str) -> String {
        let value = value.trim();
        if value.is_empty() {
            self.error(format!("{label} fehlt."));
        }
        value.to_owned()
    }
}

pub(crate) fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn iso(date: Option<Date>) -> String {
    date.map(Date::iso).unwrap_or_default()
}

/// Prüft die Eingaben und berechnet die neue Miete. Ohne Fehler enthält das Ergebnis den
/// Entwurf mit den Daten für die Vorlage.
pub fn evaluate(kind: Kind, input: &Input, contract: &Contract, sender: &Sender) -> Outcome {
    let mut check = Check {
        errors: Vec::new(),
        warnings: Vec::new(),
        facts: Vec::new(),
        composition: Vec::new(),
        limits: None,
    };
    // Schreiben bis 0.22 haben keine Zusammensetzung: die der Eingangskontrolle
    let mut filled;
    let input = if kind.has_composition() && input.zusammensetzung.is_empty() {
        filled = input.clone();
        filled.fill_composition(kind, contract);
        &filled
    } else {
        input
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
    // Ohne neue Miete ist die Zeile unter dem Betreff freiwillig
    if kind.has_rent() {
        check.text(&input.mietsache, "Mietsache");
    }
    let date = check.date(&input.datum, "Datum des Schreibens", true);
    let contract_date = check.date(&input.vertrag_vom, "Mietvertrag vom", false);
    if kind == Kind::Free {
        return free(check, input, contract, sender, date, contract_date);
    }
    if kind == Kind::Reminder {
        return overdue::evaluate(check, input, contract, sender, date, contract_date);
    }
    if kind == Kind::Deposit {
        return deposit::evaluate(check, input, contract, sender, date, contract_date);
    }
    let receipt = if !kind.needs_receipt() {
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
    let chosen = if kind.is_agreement() {
        check.month(&input.ab, "Vereinbarung ab", kind == Kind::IndexAgreement)
    } else if kind == Kind::Index {
        // Ergibt sich aus dem Zugang, siehe index_preview
        None
    } else {
        check.month(&input.ab, "Neue Miete ab", kind == Kind::Graduated)
    };
    let mut steps = if kind == Kind::GraduatedAgreement {
        steps::parse(&input.stufen).unwrap_or_else(|errors| {
            check.errors.extend(errors);
            Vec::new()
        })
    } else {
        Vec::new()
    };

    let delayed = kind == Kind::Modernization
        && receipt.is_some_and(|receipt| modernization_delayed(input, contract, receipt));
    let effective = match kind {
        Kind::Graduated | Kind::IndexAgreement => chosen,
        Kind::GraduatedAgreement => chosen.or(steps.first().map(|step| step.0)),
        // Oben schon fertig
        Kind::Free | Kind::Reminder | Kind::Deposit => None,
        Kind::Index | Kind::Comparable | Kind::Modernization => receipt.map(|receipt| {
            let earliest = match kind {
                Kind::Index => legal::index_effective(receipt),
                Kind::Modernization => legal::modernization_effective(receipt, delayed),
                _ => legal::comparable_effective(receipt),
            };
            match chosen {
                Some(month) if month < earliest => {
                    check.error(format!(
                        "Bei Zugang am {receipt} gilt die neue Miete frühestens ab {} ({}).",
                        earliest,
                        match kind {
                            Kind::Index => "§ 557b Abs. 3 BGB: übernächster Monat nach Zugang",
                            Kind::Modernization if delayed =>
                                "§ 559b Abs. 2 BGB: dritter Monat nach Zugang, sechs Monate später ohne ordnungsgemäße Ankündigung",
                            Kind::Modernization => "§ 559b Abs. 2 BGB: dritter Monat nach Zugang",
                            _ => "§ 558b Abs. 1 BGB: dritter Monat nach Zugang",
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
    let at = history.at(effective).unwrap_or(&old);
    let mut prepayment = at.prepayment;
    let mut charges = at.charges.clone();
    // Zusammensetzung aus dem Formular: Bei einer Vereinbarung bestimmt sie die Miete, sonst
    // teilt sie die feststehende auf
    let mut prepayment_changed = false;
    let composed = kind.has_composition().then(|| {
        rent::check(kind, input, &contract.unit_parts, &mut check.errors);
        let mut rent = Rent::read(input);
        if kind.is_agreement() {
            prepayment_changed = rent.prepayment != prepayment;
            prepayment = rent.prepayment;
        } else {
            rent.base = old.base;
            rent.prepayment = prepayment;
            if rent.charges_total() > prepayment {
                check.error(format!(
                    "Die Teile der Vorauszahlung ergeben zusammen {}, hinterlegt sind {}. Eine andere \
                     Vorauszahlung zuerst in der Eingangskontrolle eintragen.",
                    euro(rent.charges_total()),
                    euro(prepayment)
                ));
            }
        }
        charges.clone_from(&rent.charges);
        rent
    });
    // Gilt die Vereinbarung schon vor der ersten Stufe und ändert die Miete oder ihre
    // Aufteilung, beginnt sie mit einer eigenen Zeile
    let opening = composed.as_ref().filter(|rent| {
        steps.first().is_some_and(|step| effective < step.0)
            && rent.needs_amount(history, effective, old.base, prepayment_changed)
    });
    if let Some(rent) = opening {
        steps.insert(0, (effective, rent.base));
    } else if let (Some(rent), Some((month, first))) = (&composed, steps.first())
        && rent.base != old.base
    {
        check.warn(format!(
            "Grundmiete und Komponenten ergeben {}, bisher sind es {}. Ab {} gilt aber gleich die \
             erste Stufe mit {}, davon {} Grundmiete. Soll die neue Miete schon vorher gelten, \
             „Vereinbarung ab“ auf einen Monat vor der ersten Stufe setzen.",
            euro(rent.base),
            euro(old.base),
            month.short_month(),
            euro(*first),
            euro(first - rent.parts_total())
        ));
    }
    let unchanged_opening = opening.is_some_and(|rent| rent.base == old.base);
    let since = history.unchanged_since(effective);
    check.fact("Kaltmiete bisher", euro(old.base));
    check.fact("Unverändert seit", since.to_string());
    check.fact(
        if kind.is_agreement() {
            "Vereinbarung ab"
        } else {
            "Neue Miete ab"
        },
        effective.to_string(),
    );

    let language = input.language();
    let mut context = json!({
        "sprache": language,
        "ansprache": input.tone().code(),
        "art": kind.slug(),
        "datum": date.iso(),
        "ort": sender.city.trim(),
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
        Kind::GraduatedAgreement => graduated_agreement(
            &mut check,
            input,
            contract,
            &old,
            effective,
            &steps,
            unchanged_opening,
            composed.as_ref().unwrap_or(&Rent::default()),
            prepayment_changed,
            &mut context,
        ),
        Kind::IndexAgreement => index_agreement(
            &mut check,
            input,
            contract,
            composed.as_ref().map_or(old.base, |rent| rent.base),
            effective,
            // Ändert die Vereinbarung die Miete, zählt das Jahr ab dann
            if composed.as_ref().is_some_and(|rent| rent.base != old.base) {
                effective
            } else {
                since
            },
            &mut context,
        ),
        Kind::Modernization => modernization(
            &mut check,
            input,
            contract,
            &old,
            effective,
            (date, receipt.unwrap_or(date)),
            delayed,
            &mut context,
        ),
        Kind::Free | Kind::Reminder | Kind::Deposit => (None, String::new()),
    };
    let Some(new_base) = new_base else {
        return finish(check, None);
    };

    if let Some(existing) = history
        .amounts
        .iter()
        .find(|amount| amount.from == effective)
        && existing.base != new_base
        && (!kind.is_agreement() || (kind == Kind::IndexAgreement && new_base != old.base))
    {
        check.warn(format!(
            "Für {} ist in der Eingangskontrolle schon {} kalt hinterlegt. Hinterlegen ersetzt den Betrag.",
            effective.short_month(),
            euro(existing.base)
        ));
    }
    if kind != Kind::Graduated && (kind != Kind::IndexAgreement || new_base != old.base) {
        let later: Vec<String> = history
            .amounts
            .iter()
            .filter(|amount| amount.from > effective)
            .filter(|amount| !steps.iter().any(|step| step.0 == amount.from))
            .map(|amount| format!("{}: {}", amount.from.short_month(), euro(amount.base)))
            .collect();
        if !later.is_empty() {
            check.warn(format!(
                "Danach sind schon weitere Sollmieten hinterlegt ({}). Sie bleiben unverändert.",
                later.join(", ")
            ));
        }
    }

    // Teile der Kaltmiete bisher und neu
    let (old_parts, new_parts) = match (&composed, kind) {
        // Die Teile im Formular sind die bisherigen, sie ändern sich wie der Index
        (Some(rent), Kind::Index) => (
            rent.parts.clone(),
            rent::scaled(&rent.parts, old.base, new_base),
        ),
        (Some(rent), _) => (old.parts.clone(), rent.parts.clone()),
        (None, _) => (
            old.parts.clone(),
            carried_parts(history, effective, new_base, false),
        ),
    };
    if let Some(rent) = &composed {
        let total = if kind == Kind::Index {
            old.base
        } else {
            new_base
        };
        // Bei einer Staffelvereinbarung prüft das jede Stufe
        if kind != Kind::GraduatedAgreement && rent.parts_total() > total {
            check.error(format!(
                "Die Komponenten ergeben zusammen {}, mehr als die Nettokaltmiete von {}.",
                euro(rent.parts_total()),
                euro(total)
            ));
        }
        free_parts_hint(&mut check, kind, &rent.parts);
    }
    let parts = rent::rows(
        apartment(language),
        (old.base, &old_parts),
        (new_base, &new_parts),
        is_specification(composed.as_ref(), kind, old.base),
    );
    let charge_rows = rent::charge_rows(
        (old.prepayment, &old.charges),
        (prepayment, &charges),
        language,
    );
    let row_json = |rows: &[(String, i64, i64)]| -> Vec<Value> {
        rows.iter()
            .map(|(name, old, new)| json!({ "name": name, "alt": old, "neu": new }))
            .collect()
    };
    context["miete"] = json!({
        // Eine Indexvereinbarung beginnt mit der vereinbarten Miete. Vorlagen nennen sie
        // seit jeher als `alt`, die Miete davor steht in `bisher`.
        "alt": if kind == Kind::IndexAgreement { new_base } else { old.base },
        "bisher": old.base,
        "neu": new_base,
        "erhoehung": new_base - old.base,
        "vorauszahlung": prepayment,
        "gesamt_alt": old.base + old.prepayment,
        "gesamt_neu": new_base + prepayment,
        "vorauszahlung_alt": old.prepayment,
        "teile": row_json(&parts),
        // Vorauszahlung und Pauschalen einzeln, zusammen `vorauszahlung`
        "nebenkosten": row_json(&charge_rows),
        "nebenkosten_aufgeteilt": !charges.is_empty(),
    });
    let row = |label: &str, old: i64, new: i64| (label.to_owned(), euro(old), euro(new));
    check
        .composition
        .push(row("Nettokaltmiete", old.base, new_base));
    for (name, old_rent, new_rent) in &parts {
        check
            .composition
            .push(row(&format!("davon {name}"), *old_rent, *new_rent));
    }
    if charges.is_empty() {
        check.composition.push(row(
            "Vorauszahlung Betriebskosten",
            old.prepayment,
            prepayment,
        ));
    } else {
        for (name, old, new) in &charge_rows {
            check.composition.push(row(name, *old, *new));
        }
    }
    check.composition.push(row(
        "Gesamtmiete",
        old.base + old.prepayment,
        new_base + prepayment,
    ));
    if new_base != old.base {
        check.fact("Kaltmiete neu", euro(new_base));
        check.fact(
            if new_base > old.base {
                "Erhöhung"
            } else {
                "Senkung"
            },
            format!(
                "{} ({} %)",
                euro(new_base - old.base),
                crate::format::decimal(legal::percent_change(old.base, new_base))
            ),
        );
    }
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
        prepayment_changed,
        note,
        context,
    };
    finish(check, Some(draft))
}

/// Name des Rests nach den Komponenten
fn apartment(language: &str) -> &'static str {
    if language == "en" {
        "Apartment"
    } else {
        "Wohnung"
    }
}

/// Ob die Komponenten die Miete nur genauer beschreiben, statt sie zu ändern, siehe
/// [`rent::rows`]. Ohne Zusammensetzung im Formular (Vergleichsmiete, Modernisierung) nicht.
fn is_specification(composed: Option<&Rent>, kind: Kind, old_base: i64) -> bool {
    composed.is_some_and(|rent| !kind.is_agreement() || rent.base == old_base)
}

/// Hinweis, wo frei benannte Teile der Kaltmiete in der Eingangskontrolle bleiben
fn free_parts_hint(check: &mut Check, kind: Kind, parts: &[Part]) {
    let names: Vec<String> = parts
        .iter()
        .filter(|part| part.id.is_none())
        .map(|part| format!("„{}“", part.name))
        .collect();
    if names.is_empty() || !kind.records() {
        return;
    }
    check.warn(format!(
        "Ohne Komponente der Einheit: {}. Die Eingangskontrolle führt den Betrag als Teil der \
         Wohnung, auch bei der Miete je m², und nennt ihn im Vermerk der Sollmiete. Soll er dort \
         einzeln stehen, die Komponente unter Objekte bei der Einheit anlegen und hier auswählen.",
        names.join(", ")
    ));
}

/// Freies Schreiben: Betreff, Text und Gruß, ohne Miete und ohne Fristen. Der Entwurf
/// speichert keine Beträge, als Monat den des Schreibens.
fn free(
    mut check: Check,
    input: &Input,
    contract: &Contract,
    sender: &Sender,
    date: Option<Date>,
    contract_date: Option<Date>,
) -> Outcome {
    let subject = check.text(&input.betreff, "Betreff");
    if subject.chars().count() > 200 {
        check.error("Der Betreff hat mehr als 200 Zeichen.");
    }
    let text = check.text(&input.freitext, "Text des Schreibens");
    let Some(date) = date else {
        return finish(check, None);
    };
    let place = match input.ort.trim() {
        "" => sender.city.trim().to_owned(),
        place => place.to_owned(),
    };
    check.fact("Betreff", subject.clone());
    check.fact(
        "Ort und Datum",
        if place.is_empty() {
            date.to_string()
        } else {
            format!("{place}, {date}")
        },
    );
    let context = json!({
        "sprache": input.language(),
        "ansprache": input.tone().code(),
        "art": Kind::Free.slug(),
        "datum": date.iso(),
        "ort": place,
        "zugang": "",
        "ab": date.first_of_month().iso(),
        "empfaenger": input.empfaenger.trim(),
        "anrede": input.anrede.trim(),
        "mietsache": input.mietsache.trim(),
        "vertrag_vom": iso(contract_date),
        "klausel": "",
        "zusatz": "",
        "anlagen": lines(&input.anlagen),
        "mieter": contract.tenant,
        "einheit": contract.unit,
        "objekt": contract.property,
        "absender": sender.context(),
        "betreff": subject,
        "freitext": text,
        "gruss": closing(input),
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

pub(crate) fn finish(check: Check, draft: Option<Draft>) -> Outcome {
    let draft = if check.errors.is_empty() { draft } else { None };
    Outcome {
        errors: check.errors,
        warnings: check.warnings,
        facts: check.facts,
        composition: check.composition,
        limits: check.limits,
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
    // Steht die Stufe in der Eingangskontrolle, gilt deren Kaltmiete
    let new = match history
        .amounts
        .iter()
        .find(|amount| amount.from == effective)
    {
        Some(step) => Some(step.base),
        None => check.number(&input.neue_kaltmiete, "Neue Kaltmiete", true),
    };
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
    if !history.has_reason("graduated") && history.kind_at(effective) != "graduated" {
        check.warn("In der Eingangskontrolle ist keine Staffelmiete vermerkt. Ist im Mietvertrag eine vereinbart?");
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
        format!("Staffelstufe, Erinnerung vom {}", context_date(context)),
    )
}

/// Indexwert eines Monats: der eingetragene oder, wenn das Feld leer ist, der amtliche. Weicht
/// ein eingetragener Wert vom amtlichen ab, gibt es einen Hinweis.
fn official(
    check: &mut Check,
    vpi: Option<&Vpi>,
    text: &str,
    month: Option<Date>,
    label: &str,
) -> Option<i64> {
    let published = vpi.zip(month).and_then(|(vpi, month)| vpi.get(month));
    if text.trim().is_empty()
        && let Some(value) = published
    {
        return Some(value);
    }
    if text.trim().is_empty()
        && let (Some(vpi), Some(month)) = (vpi, month)
    {
        let latest = vpi
            .latest()
            .map(|(latest, _)| format!(" Zuletzt veröffentlicht ist {}.", latest.short_month()))
            .unwrap_or_default();
        check.error(format!(
            "{label}: Für {} gibt es keinen amtlichen Wert (Basis {} = 100).{latest} Bitte den Wert eintragen.",
            month.short_month(),
            vpi.base_year
        ));
        return None;
    }
    let value = check.number(text, label, true)?;
    if let (Some(published), Some(month), Some(vpi)) = (published, month, vpi)
        && published != value
    {
        check.warn(format!(
            "{label}: Der amtliche Wert für {} ist {} (Basis {} = 100), eingetragen ist {}.",
            month.short_month(),
            crate::format::decimal(published),
            vpi.base_year,
            crate::format::decimal(value)
        ));
    }
    Some(value)
}

/// Berechnete Werte im Formular der Indexmiete, zur Anzeige. Leer, solange etwas fehlt.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct IndexPreview {
    pub old_index: String,
    pub new_index: String,
    /// z. B. „+5,28 %“
    pub percent: String,
    /// Was davon für die Miete zählt, leer ohne Begrenzung nach Mietrecht II
    pub counted: String,
    /// Warum sich die neue Miete nicht berechnen lässt
    pub missing: String,
    /// Neue Miete ab, z. B. „02/2027“
    pub effective: String,
    pub old_base: String,
    pub new_base: String,
}

/// Stufen zur Auswahl in der Staffel-Erinnerung: alle künftigen Änderungen der Kaltmiete in der
/// Eingangskontrolle und die letzte bisherige, je (Monat, Kaltmiete, Kaltmiete davor)
pub fn graduated_steps(contract: &Contract) -> Vec<(Date, i64, i64)> {
    let month = contract.today.first_of_month();
    let mut changes = Vec::new();
    let mut previous: Option<i64> = None;
    for amount in &contract.history.amounts {
        if let Some(before) = previous
            && before != amount.base
        {
            changes.push((amount.from, amount.base, before));
        }
        previous = Some(amount.base);
    }
    let last_past = changes.iter().rposition(|change| change.0 <= month);
    changes
        .into_iter()
        .enumerate()
        .filter(|(index, change)| change.0 > month || Some(*index) == last_past)
        .map(|(_, change)| change)
        .collect()
}

/// Indexwert mit einer Nachkommastelle wie veröffentlicht, z. B. „130,0“
fn tenths(hundredths: i64) -> String {
    format!("{},{}", hundredths / 100, hundredths % 100 / 10)
}

/// „+5,28 %“ aus Hundertstel Prozent
fn signed_percent(value: i64) -> String {
    format!(
        "{}{} %",
        if value < 0 { "−" } else { "+" },
        crate::format::decimal(value.abs())
    )
}

/// Wie sich die Kaltmiete mit dem Index ändert
enum IndexChange {
    /// Genau wie der Index
    Full,
    /// Mietrecht II: über 3 % im Jahr nur zur Hälfte
    Limited(LimitedIndex),
    /// Lässt sich nicht berechnen, mit Meldung
    Unknown(String),
}

/// § 557b Abs. 4 BGB (Mietrecht II) gilt für Wohnungen in Gebieten mit gesenkter
/// Kappungsgrenze, wenn die Erklärung nach dem Inkrafttreten zugeht, auch bei bestehenden
/// Verträgen.
fn index_change(
    contract: &Contract,
    receipt: Option<Date>,
    vpi: Option<&Vpi>,
    old: (Date, i64),
    new: (Date, i64),
) -> IndexChange {
    let in_force = contract
        .reform
        .zip(receipt)
        .is_some_and(|(since, receipt)| receipt >= since);
    let residential = matches!(contract.unit_kind.as_str(), "apartment" | "");
    if !in_force || !residential || contract.reduced_cap == Some(false) {
        return IndexChange::Full;
    }
    let change = legal::limited_index(old, new, |month| vpi.and_then(|vpi| vpi.get(month)));
    match (change, contract.reduced_cap) {
        (Ok(change), _) if !change.is_limited() => IndexChange::Full,
        (Ok(change), Some(_)) => IndexChange::Limited(change),
        (_, None) => IndexChange::Unknown(
            "Der Index ist in einem Jahr um mehr als 3 % gestiegen oder gefallen. In Gebieten mit \
             gesenkter Kappungsgrenze zählt der Teil darüber nur zur Hälfte (§ 557b Abs. 4 BGB). \
             Bitte unter Objekte beim Objekt angeben, ob es in einem solchen Gebiet liegt \
             („Gesenkte Kappungsgrenze“)."
                .into(),
        ),
        (Err(month), _) => IndexChange::Unknown(format!(
            "Die Änderung des Index zählt je Jahr nur bis 3 % ganz (§ 557b Abs. 4 BGB). Für die \
             Rechnung fehlt der amtliche Wert von {}.",
            month.short_month()
        )),
    }
}

/// Indexwerte aus den Monaten (amtlich, ohne index-sync die eingetragenen), neue Miete ab dem
/// übernächsten Monat nach Zugang, neue Kaltmiete nach der Änderung des Index
pub fn index_preview(input: &Input, contract: &Contract) -> IndexPreview {
    let series = contract.series(&input.index_basis);
    let value = |text: &str, month: &str| match series.as_deref() {
        Some(vpi) => Date::parse_month(month).and_then(|month| vpi.get(month)),
        None => crate::format::parse_amount(text, false).ok().flatten(),
    };
    let old_index = value(&input.index_alt, &input.index_alt_monat);
    let new_index = value(&input.index_neu, &input.index_neu_monat);
    let effective = Date::parse(&input.zugang).map(legal::index_effective);
    let old_base = effective
        .and_then(|month| contract.history.before(month))
        .map(|amount| amount.base);
    let mut preview = IndexPreview {
        old_index: old_index.map(tenths).unwrap_or_default(),
        new_index: new_index.map(tenths).unwrap_or_default(),
        effective: effective.map(Date::short_month).unwrap_or_default(),
        old_base: old_base.map(euro).unwrap_or_default(),
        ..IndexPreview::default()
    };
    if let (Some(old), Some(new)) = (old_index, new_index)
        && old > 0
    {
        preview.percent = signed_percent(legal::percent_change(old, new));
        let months = Date::parse_month(&input.index_alt_monat)
            .zip(Date::parse_month(&input.index_neu_monat));
        let change = months.map_or(IndexChange::Full, |(from, to)| {
            let receipt = Date::parse(&input.zugang);
            index_change(contract, receipt, series.as_deref(), (from, old), (to, new))
        });
        let base = old_base.filter(|_| new != old);
        match change {
            IndexChange::Full => {
                preview.new_base = base
                    .map(|base| euro(legal::indexed(base, old, new)))
                    .unwrap_or_default();
            }
            IndexChange::Limited(change) => {
                preview.counted = signed_percent(change.percent());
                preview.new_base = base.map(|base| euro(change.rent(base))).unwrap_or_default();
            }
            IndexChange::Unknown(message) => preview.missing = message,
        }
    }
    preview
}

/// Basisjahr des Index: das eingetragene, sonst das der amtlichen Reihe, sonst 2020
fn basis(check: &mut Check, vpi: Option<&Vpi>, text: &str) -> String {
    let official = vpi.map(|vpi| vpi.base_year.to_string());
    match (text.trim(), official) {
        ("", Some(official)) => official,
        ("", None) => "2020".into(),
        (text, Some(official)) if text != official => {
            check.warn(format!(
                "Auf das Basisjahr {text} lässt sich die Reihe nicht umrechnen: Dafür braucht es \
                 alle zwölf Monatswerte des Jahres. Die Werte gelten für {official} = 100; \
                 bisheriger und neuer Wert müssen aus derselben Reihe stammen."
            ));
            text.into()
        }
        (text, _) => text.into(),
    }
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
    let series = contract.series(&input.index_basis);
    let vpi = series.as_deref();
    let old_month = check.month(
        &input.index_alt_monat,
        "Monat des bisherigen Indexwerts",
        true,
    );
    let old_index = official(check, vpi, &input.index_alt, old_month, "Indexwert bisher");
    let new_month = check.month(&input.index_neu_monat, "Monat des neuen Indexwerts", true);
    let new_index = official(check, vpi, &input.index_neu, new_month, "Indexwert neu");
    let basis = basis(check, vpi, &input.index_basis);

    let history = &contract.history;
    match (history.index_reference(), old_month) {
        (Some((from, reference)), Some(month)) if reference != month => check.warn(format!(
            "Laut Eingangskontrolle beruht die Kaltmiete seit {} auf dem Index von {}, eingetragen ist {}.",
            from.short_month(),
            reference.short_month(),
            month.short_month()
        )),
        (None, Some(month)) => check.warn(format!(
            "In der Eingangskontrolle ist kein Indexmonat hinterlegt. Bitte prüfen, ob die Kaltmiete auf dem Index von {} beruht, und ihn dort bei der Sollmiete eintragen.",
            month.short_month()
        )),
        _ => {}
    }
    match (history.kind_at(effective), history.terms.is_empty()) {
        ("index", _) => {}
        ("graduated", true) => check.warn(
            "In der Eingangskontrolle sind Staffeln vermerkt. Staffel- und Indexmiete schließen sich aus.",
        ),
        ("graduated", false) => check.error(format!(
            "Für {} ist eine Staffelmiete als Vertragsart hinterlegt. Staffel- und Indexmiete schließen sich aus.",
            effective.short_month()
        )),
        (_, false) => check.warn(format!(
            "In der Eingangskontrolle ist für {} keine Indexmiete als Vertragsart hinterlegt. Ist sie im Mietvertrag vereinbart? Sonst zuerst eine Indexvereinbarung schließen.",
            effective.short_month()
        )),
        _ => {}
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
    if new_index == old_index {
        check.error(format!(
            "Der Index ist unverändert ({}). Es gibt nichts anzupassen.",
            crate::format::decimal(old_index)
        ));
        return (None, String::new());
    }
    let falling = new_index < old_index;
    if falling {
        check.warn(format!(
            "Der Index ist gesunken ({} → {}): Die Kaltmiete sinkt. Das Schreiben teilt die \
             niedrigere Miete mit, wie sie der Mieter nach § 557b Abs. 3 BGB verlangen kann.",
            crate::format::decimal(old_index),
            crate::format::decimal(new_index)
        ));
    }
    if new_month < date.first_of_month().add_months(-3) {
        check.warn(format!(
            "Der neue Indexwert ist von {}. Üblich ist der zuletzt veröffentlichte Monat.",
            new_month.month_name()
        ));
    }
    let percent = legal::percent_change(old_index, new_index);
    let change = index_change(
        contract,
        Date::parse(&input.zugang),
        vpi,
        (old_month, old_index),
        (new_month, new_index),
    );
    let limited = match change {
        IndexChange::Full => None,
        IndexChange::Limited(change) => Some(change),
        IndexChange::Unknown(message) => {
            check.error(message);
            return (None, String::new());
        }
    };
    let calculated = match &limited {
        Some(change) => change.rent(old.base),
        None => legal::indexed(old.base, old_index, new_index),
    };
    // Steigt und fällt der Index in verschiedenen Jahren stark, kann die Begrenzung das
    // Vorzeichen umkehren
    if limited.is_some() && (calculated - old.base).signum() != (new_index - old_index).signum() {
        check.error(format!(
            "Der Index ändert sich um {}, die Kaltmiete nach der Begrenzung je Jahr (§ 557b Abs. 4 \
             BGB) aber von {} auf {}. Diesen Sonderfall erklärt das Schreiben nicht, bitte die \
             Anpassung rechtlich prüfen.",
            signed_percent(percent),
            euro(old.base),
            euro(calculated)
        ));
        return (None, String::new());
    }
    check.fact(
        "Index",
        format!(
            "{} ({}) → {} ({}), {}",
            crate::format::decimal(old_index),
            old_month.short_month(),
            crate::format::decimal(new_index),
            new_month.short_month(),
            signed_percent(percent)
        ),
    );
    let years = limited.as_ref().map_or(&[][..], |change| &change.years);
    if let Some(change) = &limited {
        for year in years {
            check.fact(
                &format!(
                    "Index {} – {}",
                    year.from.short_month(),
                    year.until.short_month()
                ),
                if year.limited {
                    format!(
                        "{}, davon zählt {}",
                        signed_percent(year.change),
                        signed_percent(year.counted)
                    )
                } else {
                    signed_percent(year.change)
                },
            );
        }
        check.fact(
            "Davon zählt für die Miete (§ 557b Abs. 4 BGB)",
            signed_percent(change.percent()),
        );
    }
    check.fact("Kaltmiete nach Index", euro(calculated));
    // Die neue Kaltmiete folgt genau dem Index, siehe index_preview
    let new = Some(calculated);
    context["index"] = json!({
        "basis": basis,
        "alt": old_index,
        "alt_monat": old_month.iso(),
        "neu": new_index,
        "neu_monat": new_month.iso(),
        "prozent": percent.abs(),
        "gesunken": falling,
        "begrenzt": limited.is_some(),
        "zaehlt": limited.as_ref().map_or(percent, LimitedIndex::percent).abs(),
        "jahre": years
            .iter()
            .map(|year| {
                json!({
                    "von": year.from.iso(),
                    "bis": year.until.iso(),
                    "monate": year.months,
                    "alt": year.old,
                    "neu": year.new,
                    "gesunken": year.new < year.old,
                    "prozent": year.change.abs(),
                    "zaehlt": year.counted.abs(),
                    "begrenzt": year.limited,
                })
            })
            .collect::<Vec<_>>(),
        "berechnet": calculated,
        "weniger": new.is_some_and(|new| new < calculated),
    });
    let note = format!(
        "Indexmiete: VPI {} {} → {} {} ({}{}), Schreiben vom {date}",
        old_month.short_month(),
        crate::format::decimal(old_index),
        new_month.short_month(),
        crate::format::decimal(new_index),
        signed_percent(percent),
        limited
            .as_ref()
            .map(|change| format!(", davon zählt {}", signed_percent(change.percent())))
            .unwrap_or_default(),
    );
    (new, note)
}

/// Ortsübliche Vergleichsmiete je m² aus der Begründung, wenn sie sich daraus ergibt: beim
/// Mietspiegel die Mitte der Spanne, bei Vergleichswohnungen die niedrigste der genannten Mieten
/// je m². Mit Herkunft für die Anzeige.
pub fn derived_comparable(input: &Input) -> Option<(i64, &'static str)> {
    match input.begruendung.as_str() {
        "mietspiegel" => {
            let from = parse_amount(&input.spanne_von, false).ok().flatten()?;
            let to = parse_amount(&input.spanne_bis, false).ok().flatten()?;
            (from > 0 && to >= from)
                .then(|| ((from + to + 1) / 2, "Mitte der Spanne des Mietspiegels"))
        }
        "wohnungen" => lines(&input.wohnungen)
            .iter()
            .filter_map(|line| rent_per_square_metre(line))
            .min()
            .map(|value| (value, "niedrigste Miete der Vergleichswohnungen")),
        _ => None,
    }
}

/// Miete je m² aus einer Zeile wie „…: Nettokaltmiete 9,80 € je m²“ oder „…: net rent €9.80
/// per m²“: die letzte Zahl vor „je m²“ bzw. „per m²“
fn rent_per_square_metre(line: &str) -> Option<i64> {
    let lower = line.to_lowercase();
    let end = lower.find("je m²").or_else(|| lower.find("per m²"))?;
    let before = &line[..end];
    let number: String = before
        .chars()
        .rev()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if number.is_empty() {
        return None;
    }
    // Dezimaltrenner ist das letzte Komma oder der letzte Punkt mit ein bis zwei Stellen danach
    let (whole, cents) = match number.rfind([',', '.']) {
        Some(position) if (1..=2).contains(&(number.len() - position - 1)) => {
            (&number[..position], &number[position + 1..])
        }
        _ => (number.as_str(), ""),
    };
    let whole: i64 = whole.replace(['.', ','], "").parse().ok()?;
    let cents: i64 = match cents.len() {
        0 => 0,
        1 => cents.parse::<i64>().ok()? * 10,
        _ => cents.parse().ok()?,
    };
    Some(whole * 100 + cents)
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
    // Ältere Schreiben haben stattdessen die neue Kaltmiete
    let percent = check.percent(&input.prozent, "Erhöhung in %");
    let entered = if percent.is_none() && !input.neue_kaltmiete.trim().is_empty() {
        check.number(&input.neue_kaltmiete, "Neue Kaltmiete der Wohnung", true)
    } else {
        None
    };
    // Leer: aus der Begründung, beim Mietspiegel die Mitte der Spanne, bei Vergleichswohnungen
    // die niedrigste ihrer Mieten
    let comparable = match (input.vergleichsmiete.trim(), derived_comparable(input)) {
        ("", Some((value, source))) => {
            check.fact(
                "Vergleichsmiete",
                format!("{} je m² ({source})", euro(value)),
            );
            Some(value)
        }
        _ => check.number(
            &input.vergleichsmiete,
            "Ortsübliche Vergleichsmiete je m²",
            true,
        ),
    };
    let cap: i64 = match input.kappung.trim() {
        "15" => 15,
        "20" => 20,
        _ => {
            check.error("Kappungsgrenze: 15 oder 20 %.");
            20
        }
    };
    match (contract.reduced_cap, cap) {
        (Some(true), 20) => check.warn(
            "Beim Objekt ist eine gesenkte Kappungsgrenze von 15 % eingetragen, gerechnet ist mit 20 %.",
        ),
        (Some(false), 15) => check.warn(
            "Beim Objekt ist die Kappungsgrenze von 20 % eingetragen, gerechnet ist mit 15 %.",
        ),
        _ => {}
    }

    match (history.kind_at(effective), history.terms.is_empty()) {
        ("standard", _) => {}
        (_, true) => check.warn("In der Eingangskontrolle sind Staffel- oder Indexmieten vermerkt. Solange eine davon vereinbart ist, ist eine Erhöhung auf die Vergleichsmiete ausgeschlossen (§ 557a Abs. 2, § 557b Abs. 2 BGB)."),
        (kind, false) => {
            let end = history
                .term_at(effective)
                .and_then(|term| history.term_end(term))
                .map(|end| format!(" bis {}", end.short_month()))
                .unwrap_or_default();
            check.error(format!(
                "Für {} ist eine {}{end} vereinbart. Solange ist eine Erhöhung auf die Vergleichsmiete ausgeschlossen (§ 557a Abs. 2, § 557b Abs. 2 BGB).",
                effective.short_month(),
                if kind == "graduated" { "Staffelmiete" } else { "Indexmiete" },
            ));
        }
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
        .map(|amount| {
            amount.base
                - if amount.parts.is_empty() {
                    surcharge
                } else {
                    amount.parts_total()
                }
        });
    // Erhöhungen nach Modernisierung seitdem bleiben außer Betracht (§ 558 Abs. 3 BGB)
    let modernization = history.modernized(three_years, effective);
    let base = match check.number(&input.ausgangsmiete, "Ausgangsmiete vor drei Jahren", false) {
        Some(base) => Some(base),
        None => computed_base,
    };
    let limit = base.map(|base| legal::cap_limit(base, cap) + modernization);
    let mut cap_text = String::new();
    if let (Some(base), Some(limit)) = (base, limit) {
        cap_text = format!(
            "{} (Miete der Wohnung am {}: {} + {cap} %{})",
            euro(limit),
            three_years.max(history.start),
            euro(base),
            if modernization > 0 {
                format!(", dazu {} Modernisierung", euro(modernization))
            } else {
                String::new()
            }
        );
        check.fact("Kappungsgrenze", cap_text.clone());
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
    // Höchstens: Vergleichsmiete und Kappungsgrenze, die niedrigere
    let max = [comparable_total, limit].into_iter().flatten().min();
    let percent_of = |rent: i64| {
        if apartment_old > 0 {
            (rent - apartment_old) * 10_000 / apartment_old
        } else {
            0
        }
    };
    let new = match (percent, entered) {
        (Some(percent), _) => {
            if percent <= 0 {
                check.error("Die Erhöhung in % muss größer als 0 sein.");
            }
            let whole = 100 * PERCENT;
            Some(legal::div_round(apartment_old * (whole + percent), whole))
        }
        (None, Some(entered)) => Some(entered),
        (None, None) => max,
    };
    let signed_percent = |rent: i64| {
        let value = legal::percent_change(apartment_old.max(1), rent);
        format!(
            "{}{} %",
            if value < 0 { "−" } else { "+" },
            crate::format::decimal(value.abs())
        )
    };
    check.limits = Some(Limits {
        comparable: match (comparable_total, comparable, area) {
            (Some(total), Some(comparable), Some(area)) => format!(
                "{} ({} je m² × {} m²)",
                euro(total),
                euro(comparable),
                crate::format::decimal(area)
            ),
            _ => String::new(),
        },
        cap: cap_text,
        max: max
            .map(|max| format!("{} ({})", euro(max), signed_percent(max)))
            .unwrap_or_default(),
        max_percent: max
            .filter(|max| *max > apartment_old)
            .map(|max| crate::format::decimal(percent_of(max)))
            .unwrap_or_default(),
        new: new
            .map(|new| format!("{} ({})", euro(new), signed_percent(new)))
            .unwrap_or_default(),
    });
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
            if let Some(comparable) = comparable {
                for own in &contract.comparables {
                    if own.per_square_metre < comparable && homes.contains(&own.line) {
                        check.warn(format!(
                            "Für die Vergleichswohnung „{}“ wird weniger gezahlt als die verlangte Vergleichsmiete von {} je m². Sie stützt die Erhöhung nicht.",
                            own.line,
                            euro(comparable)
                        ));
                    }
                }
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

/// Vereinbarung einer Staffelmiete (§ 557a BGB). `unchanged_opening`: Die erste Zeile ist der
/// Beginn mit der bisherigen Kaltmiete, also keine Stufe.
#[allow(clippy::too_many_arguments)]
fn graduated_agreement(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    old: &legal::Amount,
    effective: Date,
    steps: &[(Date, i64)],
    unchanged_opening: bool,
    rent: &Rent,
    prepayment_changed: bool,
    context: &mut Value,
) -> (Option<i64>, String) {
    let history = &contract.history;
    if steps.is_empty() {
        check.error("Mindestens eine Stufe mit Monat und Kaltmiete angeben.");
        return (None, String::new());
    }
    match history.kind_at(effective) {
        "graduated" => check.warn(format!(
            "Für {} ist schon eine Staffelmiete hinterlegt. Die neue Vereinbarung ersetzt sie.",
            effective.short_month()
        )),
        "index" => check.warn(format!(
            "Für {} ist eine Indexmiete hinterlegt. Die Staffelmiete ersetzt sie, beides zusammen geht nicht.",
            effective.short_month()
        )),
        _ => {}
    }
    let real = &steps[usize::from(unchanged_opening)..];
    let mut previous: Option<(Date, i64)> = None;
    for &(month, rent) in real {
        if month < effective {
            check.error(format!(
                "Die Stufe {} liegt vor dem Beginn der Vereinbarung ({}).",
                month.short_month(),
                effective.short_month()
            ));
        }
        match previous {
            Some((before, _)) if month <= before => check.error(format!(
                "Die Stufen bitte nach Monat aufsteigend angeben ({} nach {}).",
                month.short_month(),
                before.short_month()
            )),
            Some((before, _)) if before.months_until(month) < 12 => check.error(format!(
                "Zwischen {} und {} liegt weniger als ein Jahr. Die Miete muss jeweils mindestens ein Jahr unverändert bleiben (§ 557a Abs. 2 BGB).",
                before.short_month(),
                month.short_month()
            )),
            Some((_, before)) if rent < before => check.warn(format!(
                "Ab {} sinkt die Miete. Ist das so gewollt?",
                month.short_month()
            )),
            _ => {}
        }
        previous = Some((month, rent));
    }
    if let Some((month, total)) = real.iter().find(|step| step.1 < rent.parts_total()) {
        check.error(format!(
            "Die Komponenten ergeben zusammen {}, mehr als die Kaltmiete der Stufe ab {} von {}.",
            euro(rent.parts_total()),
            month.short_month(),
            euro(*total)
        ));
    }
    let (first_month, first_rent) = real[0];
    let since = history.unchanged_since(first_month);
    if first_rent != old.base && since.months_until(first_month) < 12 {
        check.warn(format!(
            "Die erste Stufe ({}) kommt weniger als ein Jahr nach der letzten Änderung der Miete ({since}).",
            first_month.short_month()
        ));
    }
    let last = steps[steps.len() - 1].0;
    let until = check.month(&input.laufzeit_bis, "Staffel bis", false);
    if let Some(until) = until
        && until < last
    {
        check.error(format!(
            "Die Staffel endet vor ihrer letzten Stufe ({}).",
            last.short_month()
        ));
    }
    check.fact(
        "Stufen",
        steps
            .iter()
            .map(|(month, rent)| format!("{}: {}", month.short_month(), euro(*rent)))
            .collect::<Vec<_>>()
            .join(", "),
    );
    check.fact(
        "Laufzeit",
        match until {
            Some(until) => format!("bis {}, danach gesetzliche Regeln", until.short_month()),
            None => format!("bis zur letzten Stufe {}", last.short_month()),
        },
    );
    // Je Stufe die Zusammensetzung wie beim Hinterlegen: Die Komponenten bleiben, die Wohnung
    // trägt die Änderung. Dazu die Vorauszahlung, mit der die Stufe beginnt. Die Teile stehen
    // in derselben Reihenfolge wie in miete.teile.
    let same = is_specification(Some(rent), Kind::GraduatedAgreement, old.base);
    let mut before = old.base;
    let stages: Vec<Value> = steps
        .iter()
        .map(|&(month, total)| {
            let prepayment = match history.at(month) {
                Some(amount) if !prepayment_changed => amount.prepayment,
                _ => rent.prepayment,
            };
            let parts: Vec<i64> = rent::rows(
                apartment(input.language()),
                (old.base, &old.parts),
                (total, &rent.parts),
                same,
            )
            .into_iter()
            .map(|(_, _, new)| new)
            .collect();
            let stage = json!({
                "ab": month.iso(),
                "kaltmiete": total,
                "erhoehung": total - before,
                "teile": parts,
                "vorauszahlung": prepayment,
                "gesamt": total + prepayment,
            });
            before = total;
            stage
        })
        .collect();
    context["staffel"] = json!({
        "stufen": stages,
        "bis": until.map(Date::iso),
        "letzte": last.iso(),
        // Je Komponente eine Spalte, solange die Tabelle auf die Seite passt
        "spalten": rent.parts.len() <= 2
            && rent.parts.iter().all(|part| part.name.chars().count() <= 16),
    });
    let first_change = steps
        .iter()
        .find(|step| step.1 != old.base)
        .map_or(steps[0].1, |step| step.1);
    (
        Some(first_change),
        format!("Staffelvereinbarung vom {}", context_date(context)),
    )
}

/// Vereinbarung einer Indexmiete (§ 557b BGB)
fn index_agreement(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    base: i64,
    effective: Date,
    since: Date,
    context: &mut Value,
) -> (Option<i64>, String) {
    let history = &contract.history;
    let series = contract.series(&input.index_basis);
    let vpi = series.as_deref();
    let month = check.month(&input.index_alt_monat, "Monat des Ausgangswerts", true);
    let value = official(
        check,
        vpi,
        &input.index_alt,
        month,
        "Ausgangswert des Index",
    );
    let basis = basis(check, vpi, &input.index_basis);
    match history.kind_at(effective) {
        "index" => check.warn(format!(
            "Für {} ist schon eine Indexmiete hinterlegt.",
            effective.short_month()
        )),
        "graduated" => check.warn(format!(
            "Für {} ist eine Staffelmiete hinterlegt. Die Indexmiete ersetzt sie, beides zusammen geht nicht.",
            effective.short_month()
        )),
        _ => {}
    }
    let (Some(value), Some(month)) = (value, month) else {
        return (None, String::new());
    };
    if month > effective {
        check.error(
            "Der Ausgangswert muss aus einem Monat vor dem Beginn der Vereinbarung stammen.",
        );
    }
    if let Some(date) = Date::parse(&input.datum)
        && month < date.first_of_month().add_months(-4)
    {
        check.warn(format!(
            "Der Ausgangswert ist von {}. Üblich ist der zuletzt veröffentlichte Monat.",
            month.month_name()
        ));
    }
    let first = since.add_months(12).max(effective);
    check.fact(
        "Ausgangswert",
        format!(
            "VPI ({basis} = 100) {}: {}",
            month.short_month(),
            crate::format::decimal(value)
        ),
    );
    check.fact("Erste Anpassung frühestens ab", first.short_month());
    context["index"] = json!({
        "basis": basis,
        "alt": value,
        "alt_monat": month.iso(),
        "erste_anpassung": first.iso(),
    });
    let note = format!(
        "Indexvereinbarung vom {}, Ausgangswert VPI {} {}",
        context_date(context),
        month.short_month(),
        crate::format::decimal(value)
    );
    (Some(base), note)
}

/// Betrag in Cent, leer = 0, nicht negativ
fn amount_or_zero(check: &mut Check, value: &str, label: &str) -> i64 {
    match parse_amount(value, false) {
        Ok(Some(number)) if number >= 0 => number,
        Ok(Some(_)) => {
            check.error(format!("{label} darf nicht negativ sein."));
            0
        }
        Ok(None) => 0,
        Err(message) => {
            check.error(format!("{label}: {message}."));
            0
        }
    }
}

/// Die Frist verlängert sich um sechs Monate, wenn die Modernisierung nicht ordnungsgemäß
/// angekündigt wurde oder die Erhöhung die angekündigte um mehr als 10 % übersteigt (§ 559b
/// Abs. 2 BGB). Zur Ankündigung des vereinfachten Verfahrens gehört, dass sie es nennt (§ 559c
/// Abs. 5 Nr. 1 BGB).
fn modernization_delayed(input: &Input, contract: &Contract, receipt: Date) -> bool {
    if input.mod_angekuendigt != "ja"
        || (modernization::simplified(input) && input.mod_ankuendigung_vereinfacht != "ja")
    {
        return true;
    }
    let positive = |value: &str| {
        parse_amount(value, false)
            .ok()
            .flatten()
            .filter(|amount| *amount > 0)
    };
    let possible = || {
        let costs = Costs::read(input)?;
        let monthly = costs.calculate()?.monthly;
        let earliest = legal::modernization_effective(receipt, false);
        // Nach § 559 zählt wie bisher die Erhöhung vor der Kappung
        let room = if costs.is_plain() {
            monthly
        } else {
            let old = contract.history.before(earliest)?;
            modernization::binding(modernization::caps(
                &contract.history,
                &earlier_letters(contract, receipt),
                costs.heating != Heating::No,
                (old.base - old.parts_total(), costs.area?),
                earliest,
            ))
            .room()
        };
        Some(monthly.min(room)).filter(|increase| *increase > 0)
    };
    let announced = positive(&input.mod_angekuendigt_betrag);
    let increase = positive(&input.mod_erhoehung).or_else(possible);
    matches!((announced, increase), (Some(announced), Some(increase)) if increase * 10 > announced * 11)
}

/// Frühere Erhöhungen nach Modernisierung, die der Mieter bekommen hat
fn earlier_letters(contract: &Contract, receipt: Date) -> Vec<Earlier> {
    let current = (receipt, contract.letter_id.unwrap_or(i32::MAX));
    contract
        .modernizations
        .iter()
        .filter(|letter| letter.sent && Some(letter.id) != contract.letter_id)
        .filter(|letter| (letter.receipt, letter.id) < current)
        .cloned()
        .collect()
}

/// Sperre nach einer Erhöhung im vereinfachten Verfahren (§ 559c Abs. 4 BGB), auch fürs Formular
pub fn modernization_block(input: &Input, contract: &Contract) -> Option<Earlier> {
    let receipt = Date::parse(&input.zugang)?;
    earlier_letters(contract, receipt)
        .into_iter()
        .filter(|letter| letter.simplified && receipt <= letter.blocked_until())
        .max_by_key(|letter| letter.receipt)
}

/// Prüft die Sperre für eine Erhöhung nach § 559 oder § 559e BGB
fn check_block(check: &mut Check, input: &Input, contract: &Contract, receipt: Date) {
    let Some(letter) = modernization_block(input, contract) else {
        return;
    };
    let until = letter.blocked_until();
    match input.mod_ausnahme.as_str() {
        "pflicht" => check.warn(format!(
            "Trotz der Sperre bis {until} nach dem vereinfachten Verfahren (Schreiben vom {}): \
             Die gesetzliche Pflicht zur Maßnahme darf damals weder bekannt noch erkennbar gewesen \
             sein (§ 559c Abs. 4 Nr. 1 BGB).",
            letter.date
        )),
        "weg" if receipt >= letter.receipt.add_months(24) => check.warn(format!(
            "Trotz der Sperre bis {until} nach dem vereinfachten Verfahren (Schreiben vom {}): \
             Der Beschluss der Wohnungseigentümer darf frühestens vom {} sein (§ 559c Abs. 4 Nr. 2 \
             BGB).",
            letter.date,
            letter.receipt.add_months(24)
        )),
        "weg" => check.error(format!(
            "Der Beschluss der Wohnungseigentümer muss mindestens zwei Jahre nach der Erhöhung im \
             vereinfachten Verfahren gefasst sein, also frühestens am {} (§ 559c Abs. 4 Nr. 2 BGB).",
            letter.receipt.add_months(24)
        )),
        _ => check.error(format!(
            "Nach der Erhöhung im vereinfachten Verfahren (Schreiben vom {}, Zugang {}) sind \
             Erhöhungen nach § 559 und § 559e BGB fünf Jahre gesperrt, bis {until} (§ 559c Abs. 4 \
             BGB). Möglich ist nur das vereinfachte Verfahren bis zur Kostengrenze oder eine der \
             gesetzlichen Ausnahmen.",
            letter.date, letter.receipt
        )),
    }
}

/// Kostengrenze des vereinfachten Verfahrens nach dem Zugang der Ankündigung
fn announced_limit(check: &mut Check, input: &Input, contract: &Contract, receipt: Date) -> i64 {
    let announced = if input.mod_angekuendigt == "ja" {
        check.date(&input.mod_angekuendigt_am, "Zugang der Ankündigung", false)
    } else {
        None
    };
    if let (Some(announced), Some(finished)) = (announced, Date::parse(&input.mod_abschluss))
        && announced > finished
    {
        check.error("Die Ankündigung liegt nach dem Abschluss der Maßnahmen.");
    }
    modernization::cost_limit(input, contract.reform, receipt).unwrap_or_else(|| {
        if input.mod_angekuendigt_am.trim().is_empty() {
            check.error(format!(
                "Bitte eintragen, wann der Mieter die Ankündigung bekommen hat. Davon hängt ab, \
                 ob das vereinfachte Verfahren bis {} oder bis {} geht.",
                euro(modernization::SIMPLIFIED_LIMIT),
                euro(modernization::SIMPLIFIED_LIMIT_REFORM)
            ));
        }
        // Die Meldung zum Datum genügt
        modernization::SIMPLIFIED_LIMIT_REFORM
    })
}

/// Kostengrenze des vereinfachten Verfahrens abzüglich der Kosten früherer Erhöhungen in fünf
/// Jahren (§ 559c Abs. 1 und 2 BGB), dazu diese Kosten
fn simplified_limit(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    claimed: i64,
    receipt: Date,
    effective: Date,
) -> (i64, i64) {
    let letters = earlier_letters(contract, receipt);
    let mut used: i64 = letters
        .iter()
        .filter(|letter| letter.is_recent(receipt))
        .map(|letter| letter.claimed)
        .sum();
    if input.mod_frueher.trim().is_empty() {
        for month in modernization::unknown_months(&contract.history, &letters, receipt, effective)
        {
            check.error(format!(
                "Seit {} gilt eine Erhöhung nach Modernisierung, zu der hier kein Schreiben \
                 vorliegt. Die damals für die Wohnung geltend gemachten Kosten unter „Frühere \
                 Kosten“ eintragen, sie mindern die Kostengrenze (§ 559c Abs. 2 BGB).",
                month.short_month()
            ));
        }
    } else {
        used += amount_or_zero(check, &input.mod_frueher, "Frühere Kosten");
    }
    let total = announced_limit(check, input, contract, receipt);
    let limit = (total - used).max(0);
    if claimed > limit {
        let reduced = if used > 0 {
            format!(
                " ({} abzüglich {} aus Erhöhungen der letzten fünf Jahre, § 559c Abs. 2 BGB)",
                euro(total),
                euro(used)
            )
        } else {
            String::new()
        };
        let raised = euro(modernization::SIMPLIFIED_LIMIT_REFORM);
        let reform = match contract.reform {
            _ if total == modernization::SIMPLIFIED_LIMIT_REFORM => String::new(),
            None => format!(
                " Die Grenze von {raised} nach Mietrecht II gilt erst ab dem Tag nach der \
                 Verkündung. Das Datum dann unter „Absender“ eintragen."
            ),
            Some(since) if receipt < since => format!(" Die Grenze von {raised} gilt ab {since}."),
            Some(since) => format!(
                " Die Grenze von {raised} gilt nicht für Maßnahmen, die vor dem {since} \
                 angekündigt wurden."
            ),
        };
        check.error(format!(
            "Das vereinfachte Verfahren geht nur bis {} geltend gemachte Kosten für die \
             Wohnung{reduced}, hier sind es {}. Geringere Kosten geltend machen oder ohne das \
             vereinfachte Verfahren rechnen.{reform}",
            euro(limit),
            euro(claimed)
        ));
    }
    (limit, used)
}

/// Mieterhöhung nach Modernisierung (§§ 559 bis 559f BGB), Rechenweg in modernization.rs
#[allow(clippy::too_many_arguments)]
fn modernization(
    check: &mut Check,
    input: &Input,
    contract: &Contract,
    old: &legal::Amount,
    effective: Date,
    (date, receipt): (Date, Date),
    delayed: bool,
    context: &mut Value,
) -> (Option<i64>, String) {
    let history = &contract.history;
    // Bei Staffel- und Indexmiete nicht vorgesehen, siehe Kind::allowed
    match history.kind_at(effective) {
        "index" => check.error(
            "Bei einer Indexmiete ist keine Erhöhung nach Modernisierung vorgesehen. Die Miete \
             ändert sich nur über den Index.",
        ),
        "graduated" => check.error(
            "Während einer Staffelmiete ist eine Erhöhung nach Modernisierung ausgeschlossen \
             (§ 557a Abs. 2 BGB).",
        ),
        _ => {}
    }
    let simplified = modernization::simplified(input);
    let heating = modernization::heating(input);
    let funded = heating == Heating::Funded;
    let measures = lines(&input.mod_massnahmen);
    if measures.is_empty() {
        check.error("Bitte die durchgeführten Maßnahmen beschreiben, eine je Zeile.");
    }
    let finished = check.date(&input.mod_abschluss, "Abschluss der Maßnahmen", true);
    if let Some(finished) = finished
        && finished > date
    {
        check.error(
            "Die Erhöhung ist erst nach Abschluss der Maßnahmen möglich (§ 559 Abs. 1 BGB).",
        );
    }
    let total_costs = check.number(&input.mod_kosten, "Kosten der Maßnahmen", true);
    let fossil = if funded && !simplified {
        amount_or_zero(check, &input.mod_fossil, "Kosten der Gas- oder Ölheizung")
    } else {
        0
    };
    // Sonst ersetzt die Pauschale die Angabe, siehe Costs::read
    if !simplified && (!funded || fossil > 0) {
        let upkeep = amount_or_zero(check, &input.mod_instandhaltung, "Instandhaltungsanteil");
        if upkeep == 0 && funded {
            check.warn(
                "Kein Erhaltungsanteil für die Gas- oder Ölheizung: Für sie gilt die Pauschale von \
                 15 % nicht (§ 559e Abs. 2 Satz 2 BGB), der tatsächliche Anteil ist zu schätzen.",
            );
        } else if upkeep == 0 {
            check.warn(
                "Kein Instandhaltungsanteil: Kosten, die für fällige Erhaltungsmaßnahmen ohnehin \
                 angefallen wären, gehören nicht zu den umlagefähigen Kosten (§ 559 Abs. 2 BGB).",
            );
        }
    }
    let funding = amount_or_zero(check, &input.mod_drittmittel, "Drittmittel");
    if funded && funding == 0 {
        check.error(
            "§ 559e BGB setzt voraus, dass eine Förderung in Anspruch genommen wurde: Drittmittel \
             eintragen. Ohne Förderung gilt § 559 BGB mit 8 %, dann „Heizungstausch ohne \
             Förderung“ wählen.",
        );
    }
    let area = check.number(&input.flaeche, "Wohnfläche", true);
    let total_area = match input.mod_flaeche_gesamt.trim() {
        "" => None,
        _ => check.number(
            &input.mod_flaeche_gesamt,
            "Wohnfläche aller Wohnungen",
            false,
        ),
    };
    if let (Some(area), Some(total)) = (area, total_area)
        && total < area
    {
        check.error("Die Wohnfläche aller Wohnungen ist kleiner als die dieser Wohnung.");
    }
    let (Some(total_costs), Some(area), Some(costs)) = (total_costs, area, Costs::read(input))
    else {
        return (None, String::new());
    };
    if fossil > total_costs {
        check.error("Die Kosten der Gas- oder Ölheizung sind höher als die Kosten insgesamt.");
    }
    let Some(result) = costs.calculate().filter(|result| result.eligible > 0) else {
        check.error("Nach Abzug von Instandhaltung und Drittmitteln bleiben keine Kosten.");
        return (None, String::new());
    };
    let Calculation {
        eligible,
        share,
        yearly,
        monthly,
        ..
    } = result;

    let claimed = costs.claimed().unwrap_or(0);
    let (mut limit, mut used) = (0, 0);
    if simplified {
        (limit, used) = simplified_limit(check, input, contract, claimed, receipt, effective);
        check.fact(
            "Vereinfachtes Verfahren",
            format!(
                "{} geltend gemacht, möglich sind {}{}",
                euro(claimed),
                euro(limit),
                if used > 0 {
                    format!(" (schon {} in fünf Jahren)", euro(used))
                } else {
                    String::new()
                }
            ),
        );
        check.warn(format!(
            "Nach dem vereinfachten Verfahren sind Erhöhungen nach § 559 und § 559e BGB bis {} \
             gesperrt (§ 559c Abs. 4 BGB).",
            receipt.add_months(60)
        ));
        if heating != Heating::No {
            check.warn(
                "Beim Heizungstausch bleibt der Härteeinwand des Mieters auch im vereinfachten \
                 Verfahren möglich (§ 559c Abs. 1 Satz 3 BGB).",
            );
        }
    } else {
        check_block(check, input, contract, receipt);
    }
    let letters = earlier_letters(contract, receipt);
    for letter in contract.modernizations.iter().filter(|letter| {
        !letter.sent && Some(letter.id) != contract.letter_id && letter.receipt <= receipt
    }) {
        check.warn(format!(
            "Das Schreiben vom {} zu einer Modernisierung ist weder hinterlegt noch per Mail \
             verschickt und zählt hier nicht mit. Hat der Mieter es bekommen, zuerst hinterlegen.",
            letter.date
        ));
    }

    // Kappungsgrenzen (§ 559 Abs. 3a, § 559e Abs. 3 BGB). Erhöhungen nach § 558 und § 560
    // zählen nicht mit.
    let caps = modernization::caps(
        history,
        &letters,
        heating != Heating::No,
        (old.base - old.parts_total(), area),
        effective,
    );
    let cap = modernization::binding(caps);
    let room = cap.room();
    let maximum = monthly.min(room);
    if maximum <= 0 {
        check.error(format!(
            "Die Kappungsgrenze von {} im Monat{} ist mit früheren Erhöhungen nach Modernisierung \
             in den letzten sechs Jahren ({}) schon ausgeschöpft.",
            euro(cap.total),
            if caps.1 == Some(cap) {
                " für Heizungen"
            } else {
                ""
            },
            euro(cap.used)
        ));
        return (None, String::new());
    }
    let increase = match input.mod_erhoehung.trim() {
        "" => maximum,
        _ => match check.number(&input.mod_erhoehung, "Erhöhung je Monat", false) {
            Some(chosen) if chosen > maximum => {
                check.error(format!(
                    "Höchstens {} im Monat sind möglich.",
                    euro(maximum)
                ));
                maximum
            }
            Some(chosen) => chosen,
            None => maximum,
        },
    };
    if delayed {
        check.warn(if input.mod_angekuendigt != "ja" {
            "Ohne Ankündigung nach § 555c BGB gilt die neue Miete erst sechs Monate später \
             (§ 559b Abs. 2 BGB)."
        } else if simplified && input.mod_ankuendigung_vereinfacht != "ja" {
            "Die Ankündigung muss das vereinfachte Verfahren nennen (§ 559c Abs. 5 Nr. 1 BGB). \
             Ohne diese Angabe gilt die neue Miete erst sechs Monate später (§ 559b Abs. 2 BGB)."
        } else {
            "Die Erhöhung liegt mehr als 10 % über der angekündigten: Die neue Miete gilt erst \
             sechs Monate später (§ 559b Abs. 2 BGB)."
        });
    }
    if result.flat_rate > 0 {
        check.fact(
            "Erhaltungsanteil pauschal",
            format!("{} % = {}", result.flat_rate, euro(result.flat_upkeep)),
        );
    }
    if costs.halved {
        check.fact(
            "Wärmepumpe ohne Nachweis",
            format!("die Hälfte von {}", euro(result.remaining)),
        );
    }
    check.fact("Umlagefähige Kosten", euro(eligible));
    if share != eligible {
        check.fact("Anteil der Wohnung", euro(share));
    }
    check.fact(
        &format!("{} % im Jahr", result.rate),
        format!("{} = {} im Monat", euro(yearly), euro(monthly)),
    );
    let describe = |cap: &Cap| {
        format!(
            "{} im Monat ({} je m²{})",
            euro(cap.total),
            euro(cap.per_square_metre),
            if cap.used > 0 {
                format!(", davon schon {} in sechs Jahren", euro(cap.used))
            } else {
                String::new()
            }
        )
    };
    check.fact("Kappungsgrenze", describe(&caps.0));
    if let Some(cap) = &caps.1 {
        check.fact("Kappungsgrenze für Heizungen", describe(cap));
    }
    context["modernisierung"] = json!({
        "massnahmen": measures,
        "abschluss": finished.map(Date::iso),
        "kosten": costs.costs,
        "instandhaltung": result.upkeep,
        "drittmittel": funding,
        "umlagefaehig": eligible,
        "flaeche": area,
        "flaeche_gesamt": total_area,
        "anteil": share,
        "jaehrlich": yearly,
        "monatlich": monthly,
        // Die engere Grenze: allgemein oder für Heizungen
        "kappung": cap.total,
        "kappung_qm": cap.per_square_metre,
        "bisher_umgelegt": cap.used,
        "gekappt": room < monthly,
        "erhoehung": increase,
        "verzoegert": delayed,
        // § 559c: vereinfachtes Verfahren
        "vereinfacht": simplified,
        "geltend": claimed,
        "kostengrenze": limit,
        "frueher_geltend": used,
        // § 559e: "foerderung", § 559: "ohne", leer bei einer anderen Maßnahme
        "heizung": match heating {
            Heating::Funded => "foerderung",
            Heating::Unfunded => "ohne",
            Heating::No => "",
        },
        "satz": result.rate,
        "pauschale": result.flat_rate,
        "pauschal": result.flat_upkeep,
        // Nach Angabe, bei § 559e nur für eine Gas- oder Ölheizung
        "instandhaltung_konkret": costs.upkeep,
        "kosten_fossil": costs.fossil,
        // § 559f: nur die Hälfte von `verbleibend`
        "halbiert": costs.halved,
        "verbleibend": result.remaining,
        "kappung_heizung": caps.1 == Some(cap),
        // § 561: bei § 559e erst seit Mietrecht II
        "kuendigungsrecht": !funded || contract.reform.is_some_and(|since| receipt >= since),
    });
    let first = measures.first().cloned().unwrap_or_default();
    let label = match (funded, simplified) {
        (false, false) => "Modernisierung",
        (false, true) => "Modernisierung (§ 559c BGB)",
        (true, false) => "Modernisierung (§ 559e BGB)",
        (true, true) => "Modernisierung (§§ 559e, 559c BGB)",
    };
    (Some(old.base + increase), format!("{label}: {first}"))
}

/// Das Schreiben muss das vereinfachte Verfahren nennen (§ 559c Abs. 3 Satz 2 BGB), eine
/// Erhöhung nach § 559e erläutern (§ 559b Abs. 1 BGB) und bei einer begrenzten Indexmiete die
/// Rechnung zeigen. Eine eigene Vorlage aus der Zeit davor tut das nicht: Meldung dazu, sonst
/// None.
pub fn missing_explanation(template: &str, context: &Value, tex: &str) -> Option<String> {
    let details = &context["modernisierung"];
    let limit_explained = ["Abs.~4", "Abs. 4", "557b(4)"]
        .iter()
        .any(|text| tex.contains(text));
    let missing = if details["vereinfacht"] == true && !tex.contains("559c") {
        "das vereinfachte Verfahren (§ 559c BGB)"
    } else if details["heizung"] == "foerderung" && !tex.contains("559e") {
        "die Erhöhung nach § 559e BGB"
    } else if context["index"]["begrenzt"] == true && !limit_explained {
        "die Begrenzung der Indexmiete (§ 557b Abs. 4 BGB)"
    } else {
        return None;
    };
    Some(format!(
        "Die eigene Vorlage {template} nennt {missing} nicht. Das ist für die Erhöhung nötig: die \
         Vorlage unter „Vorlagen“ zurücksetzen oder nach der mitgelieferten ergänzen."
    ))
}

/// Neue Sollmiete für die Eingangskontrolle
pub struct NewAmount {
    pub from: Date,
    pub base: i64,
    pub prepayment: i64,
    /// Die Vorauszahlung einer schon hinterlegten Sollmiete ersetzen, sonst bleibt sie
    pub replace_prepayment: bool,
    /// Aufteilung der Kaltmiete auf Komponenten
    pub parts: Vec<Part>,
    /// Teile der Vorauszahlung
    pub charges: Vec<Charge>,
    /// Die Aufteilung auch dann ersetzen, wenn `parts` leer ist. Sonst bleibt die vorhandene.
    pub replace_parts: bool,
    /// Indexmiete: Monat des Index, auf dem die neue Kaltmiete beruht
    pub index_month: Option<Date>,
}

/// Vertragsart für die Eingangskontrolle
pub struct NewTerm {
    /// graduated oder index
    pub kind: &'static str,
    pub from: Date,
    pub until: Option<Date>,
    pub agreed_on: Date,
}

/// Was „Hinterlegen“ in die Eingangskontrolle schreibt
pub struct Entries {
    pub reason: &'static str,
    pub note: String,
    pub amounts: Vec<NewAmount>,
    pub term: Option<NewTerm>,
    /// Indexvereinbarung: Monat des Ausgangswerts, gilt für die Sollmiete zu Beginn der
    /// Vereinbarung (term.from)
    pub index_base: Option<Date>,
}

impl Entries {
    /// Meldung nach dem Hinterlegen
    pub fn describe(&self) -> String {
        match (&self.term, self.amounts.as_slice()) {
            (Some(term), []) => format!(
                "Die Indexmiete ab {} steht als Vertragsart in der Eingangskontrolle.",
                term.from.short_month()
            ),
            (Some(term), _) if term.kind == "index" => format!(
                "Die Indexmiete ab {} steht als Vertragsart mit ihrer Miete in der Eingangskontrolle.",
                term.from.short_month()
            ),
            (Some(term), amounts) => format!(
                "Die Staffelmiete ab {} steht mit {} Stufen in der Eingangskontrolle.",
                term.from.short_month(),
                amounts.len()
            ),
            (None, [amount, ..]) => format!(
                "Die neue Kaltmiete ab {} steht in der Eingangskontrolle.",
                amount.from.short_month()
            ),
            (None, []) => String::new(),
        }
    }
}

impl Draft {
    /// Ob die Vereinbarung zu ihrem Beginn eine eigene Sollmiete einträgt
    fn opens_with(&self, rent: &Rent, history: &History) -> bool {
        rent.needs_amount(
            history,
            self.effective,
            self.old_base,
            self.prepayment_changed,
        )
    }

    /// Sollmiete einer Vereinbarung ab einem Monat mit ihrer Zusammensetzung
    fn agreed(&self, rent: &Rent, from: Date, base: i64, history: &History) -> NewAmount {
        NewAmount {
            from,
            base,
            prepayment: match history.at(from) {
                Some(amount) if !self.prepayment_changed => amount.prepayment,
                _ => rent.prepayment,
            },
            replace_prepayment: self.prepayment_changed,
            parts: rent.parts.clone(),
            charges: rent.charges.clone(),
            replace_parts: true,
            index_month: None,
        }
    }

    /// Sollmieten und Vertragsart, die zu diesem Schreiben in die Eingangskontrolle gehören
    pub fn entries(&self, kind: Kind, input: &Input, history: &History) -> Entries {
        let prepayment = |month: Date| {
            history
                .at(month)
                .map_or(self.prepayment, |amount| amount.prepayment)
        };
        let charges = |month: Date| {
            history
                .at(month)
                .map(|amount| amount.charges.clone())
                .unwrap_or_default()
        };
        // Schreiben bis 0.22 ohne Zusammensetzung: die Aufteilung der Eingangskontrolle
        let composed =
            (kind.has_composition() && input.zusammensetzung == "ja").then(|| Rent::read(input));
        let mut entries = Entries {
            reason: kind.reason(),
            note: self.note.clone(),
            amounts: Vec::new(),
            term: None,
            index_base: None,
        };
        match kind {
            Kind::GraduatedAgreement => {
                let mut steps = steps::parse(&input.stufen).unwrap_or_default();
                if let Some(rent) = &composed
                    && steps.first().is_some_and(|step| self.effective < step.0)
                    && self.opens_with(rent, history)
                {
                    steps.insert(0, (self.effective, rent.base));
                }
                for (from, base) in steps {
                    entries.amounts.push(match &composed {
                        Some(rent) => self.agreed(rent, from, base, history),
                        None => NewAmount {
                            from,
                            base,
                            prepayment: prepayment(from),
                            replace_prepayment: false,
                            parts: carried_parts(history, from, base, false),
                            charges: charges(from),
                            replace_parts: false,
                            index_month: None,
                        },
                    });
                }
                entries.term = Some(NewTerm {
                    kind: "graduated",
                    from: self.effective,
                    until: Date::parse_month(&input.laufzeit_bis),
                    agreed_on: self.date,
                });
            }
            Kind::IndexAgreement => {
                // Ohne Änderung an Miete und Aufteilung bleibt die Sollmiete, wie sie ist
                if let Some(rent) = composed.filter(|rent| self.opens_with(rent, history)) {
                    entries
                        .amounts
                        .push(self.agreed(&rent, self.effective, rent.base, history));
                }
                entries.term = Some(NewTerm {
                    kind: "index",
                    from: self.effective,
                    until: None,
                    agreed_on: self.date,
                });
                entries.index_base = Date::parse_month(&input.index_alt_monat);
            }
            // Trägt nichts ein, siehe Kind::records
            Kind::Free | Kind::Reminder | Kind::Deposit => {}
            Kind::Graduated | Kind::Index | Kind::Comparable | Kind::Modernization => {
                let scale = kind == Kind::Index;
                let (parts, charges) = match &composed {
                    Some(rent) if scale => (
                        rent::scaled(&rent.parts, self.old_base, self.new_base),
                        rent.charges.clone(),
                    ),
                    Some(rent) => (rent.parts.clone(), rent.charges.clone()),
                    None => (
                        carried_parts(history, self.effective, self.new_base, scale),
                        charges(self.effective),
                    ),
                };
                entries.amounts.push(NewAmount {
                    from: self.effective,
                    base: self.new_base,
                    prepayment: self.prepayment,
                    replace_prepayment: false,
                    parts,
                    charges,
                    replace_parts: composed.is_some(),
                    index_month: if kind == Kind::Index {
                        Date::parse_month(&input.index_neu_monat)
                    } else {
                        None
                    },
                });
            }
        }
        entries
    }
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
    use crate::{deposit::Deposit, legal::Amount};

    pub fn contract() -> Contract {
        let d = |text| Date::parse(text).unwrap();
        let amount = |from, base, prepayment, reason: &str| Amount {
            from: d(from),
            base,
            prepayment,
            reason: reason.into(),
            parts: Vec::new(),
            charges: Vec::new(),
            index_month: None,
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
            components: vec!["Stellplatz 3".into()],
            unit_parts: vec![crate::components::UnitPart {
                id: 7,
                kind: "parking".into(),
                name: "Stellplatz 3".into(),
            }],
            lease_date: String::new(),
            clause: String::new(),
            language: "de".into(),
            informal: false,
            addressees: Vec::new(),
            comparables: Vec::new(),
            modernizations: Vec::new(),
            reform: None,
            reduced_cap: None,
            letter_id: None,
            history: History {
                start: d("2022-01-01"),
                end: None,
                amounts: vec![
                    amount("2022-01-01", 65_000, 18_000, "contract"),
                    amount("2023-06-01", 68_000, 18_000, "contract"),
                    amount("2024-07-01", 68_000, 20_000, "prepayment"),
                    amount("2027-06-01", 72_000, 20_000, "contract"),
                ],
                terms: Vec::new(),
                cap: legal::CAP,
            },
            today: d("2026-12-16"),
            vpi: None,
            arrears: Arrears {
                total: 126_000,
                months: vec![(d("2026-11-01"), 38_000), (d("2026-12-01"), 88_000)],
                base_rates: vec![(d("2026-01-01"), 127), (d("2026-07-01"), 152)],
                ..Arrears::default()
            },
            deposit: Deposit {
                kind: "account".into(),
                received: 200_000,
                interest: 2_340,
                ..Deposit::default()
            },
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

    /// Beispiele, mit denen eine Vorlage geprüft wird: je Art eins, bei der Modernisierung eins
    /// je Verfahren
    /// Mietverhältnis, bei dem Mietrecht II die Indexmiete begrenzt: im zweiten Jahr 5 %
    pub fn limited_contract() -> Contract {
        let values = [
            ("2023-03", 11_740),
            ("2024-03", 11_860),
            ("2025-03", 12_453),
            ("2026-03", 12_300),
            ("2026-11", 12_360),
        ];
        Contract {
            reform: Date::parse("2026-12-18"),
            reduced_cap: Some(true),
            vpi: Some(Vpi {
                base_year: 2020,
                values: values
                    .iter()
                    .filter_map(|(month, value)| Some((Date::parse_month(month)?, *value)))
                    .collect(),
                rebased_from: None,
            }),
            ..contract()
        }
    }

    /// Jede Art mit allen Abschnitten, die ihre Vorlage haben kann
    pub fn cases(kind: Kind) -> Vec<(Input, Contract)> {
        let mut cases: Vec<_> = inputs(kind)
            .into_iter()
            .map(|input| (input, contract()))
            .collect();
        if kind == Kind::Index {
            cases.push((input(kind), limited_contract()));
        }
        cases
    }

    pub fn inputs(kind: Kind) -> Vec<Input> {
        let mut inputs = vec![input(kind)];
        if kind == Kind::Modernization {
            for (simplified, heating) in [
                (true, ""),
                (false, "foerderung"),
                (true, "foerderung"),
                (false, "ohne"),
            ] {
                let mut input = input(kind);
                input.mod_heizung = heating.into();
                if simplified {
                    input.mod_vereinfacht = "ja".into();
                    input.mod_ankuendigung_vereinfacht = "ja".into();
                    input.mod_kosten = "36000".into();
                }
                inputs.push(input);
            }
        }
        if kind == Kind::Deposit {
            // Nachzahlung, Einbehalt mit IBAN und Bürgschaft
            let mut owed = input(kind);
            owed.kaution_betrag = "500,00".into();
            inputs.push(owed);
            let mut retained = input(kind);
            retained.kaution_einbehalt = "200,00".into();
            retained.kaution_iban = "DE02 1203 0000 0000 2020 51".into();
            retained.kaution_rueckgabe = "2026-11-30".into();
            inputs.push(retained);
            for security in ["pledge", "guarantee"] {
                for deductions in [true, false] {
                    let mut input = input(kind);
                    input.kaution_art = security.into();
                    if !deductions {
                        input.kaution_abzuege.clear();
                    }
                    inputs.push(input);
                }
            }
        }
        if kind == Kind::Reminder {
            for stage in ["mahnung", "letzte"] {
                let mut input = input(kind);
                input.mahn_stufe = stage.into();
                input.mahn_bezug = "2026-12-07".into();
                input.mahn_zinsen = "ja".into();
                input.mahn_weiteres = "Rest der Abrechnung 2025".into();
                input.mahn_weiteres_betrag = "85,40".into();
                inputs.push(input);
            }
        }
        inputs
    }

    pub fn input(kind: Kind) -> Input {
        let contract = contract();
        let mut input = Input::prefill(kind, &contract, None, None);
        input.vertrag_vom = "2021-11-20".into();
        input.klausel = "§ 4".into();
        input.anlagen = "Auszug aus dem Mietspiegel".into();
        match kind {
            Kind::Graduated | Kind::Reminder | Kind::Deposit => {}
            Kind::Index => {
                input.index_alt = "117,4".into();
                input.index_alt_monat = "2023-03".into();
                input.index_neu = "123,6".into();
                input.index_neu_monat = "2026-11".into();
            }
            Kind::Comparable => {
                input.begruendung = "mietspiegel".into();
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
            Kind::GraduatedAgreement => {
                input.stufen = steps::from_lines("2027-03 700,00\n2028-03 720\n03/2029: 745 €");
                input.laufzeit_bis = "2030-02".into();
            }
            Kind::IndexAgreement => {
                input.ab = "2027-02".into();
                input.index_alt = "121,4".into();
                input.index_alt_monat = "2026-11".into();
            }
            Kind::Modernization => {
                input.mod_massnahmen =
                    "Wärmedämmung der Fassade\nEinbau von Fenstern mit Dreifachverglasung".into();
                input.mod_abschluss = "2026-10-15".into();
                input.mod_kosten = "60000".into();
                input.mod_instandhaltung = "12000".into();
                input.mod_drittmittel = "6000".into();
                input.mod_flaeche_gesamt = "300".into();
            }
            Kind::Free => {
                input.betreff = "Wartung der Heizung am 20. Januar 2027".into();
                input.freitext = "am Mittwoch, dem 20.01.2027, wartet die Firma Muster & Söhne \
                    die Heizung.\nBitte ermöglichen Sie zwischen 8 und 12 Uhr den Zugang.\n\n\
                    Bitte denken Sie an:\n- den Zugang zum Keller\n- [100 %] freie Heizkörper \
                    #1\n\n[Vielen] Dank! {} $ ~ ^ \\ _"
                    .into();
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
    fn comparable_rent_from_reasoning() {
        let mut input = Input {
            begruendung: "mietspiegel".into(),
            spanne_von: "8,40".into(),
            spanne_bis: "10,60".into(),
            ..Input::default()
        };
        assert_eq!(derived_comparable(&input).map(|(v, _)| v), Some(950));
        input.begruendung = "wohnungen".into();
        input.wohnungen = "Weg 1, Wohnung 2, 70 m²: Nettokaltmiete 9,80 € je m²\n\
                           Gasse 3: net rent €10.20 per m²\n\
                           Platz 5, 65 m²: Nettokaltmiete 9 € je m²"
            .into();
        assert_eq!(derived_comparable(&input).map(|(v, _)| v), Some(900));
        input.begruendung = "gutachten".into();
        assert_eq!(derived_comparable(&input), None);
        // Ausgefüllt wird nur, wenn das Feld leer ist
        let outcome = run(Kind::Comparable, |input| {
            input.vergleichsmiete.clear();
            input.neue_kaltmiete.clear();
        });
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert!(
            outcome
                .facts
                .iter()
                .any(|(label, _)| label == "Vergleichsmiete")
        );
    }

    #[test]
    fn modernization_eight_percent_with_cap() {
        // 60.000 − 12.000 − 6.000 = 42.000 €, Anteil nach Fläche, 8 % im Jahr
        let outcome = run(Kind::Modernization, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.expect("Entwurf");
        let increase = draft.new_base - draft.old_base;
        let context = &draft.context["modernisierung"];
        assert_eq!(context["umlagefaehig"], 4_200_000);
        assert_eq!(increase, context["erhoehung"].as_i64().unwrap());
        assert!(increase > 0 && increase <= context["kappung"].as_i64().unwrap());
        // Ohne Ankündigung sechs Monate später
        let late = run(Kind::Modernization, |input| input.mod_angekuendigt.clear());
        let late = late.draft.expect("Entwurf");
        assert_eq!(draft.effective.add_months(6), late.effective);
    }

    /// Früheres Schreiben zu einer Modernisierung
    fn earlier(
        receipt: &str,
        effective: &str,
        increase: i64,
        change: impl FnOnce(&mut Input),
    ) -> Earlier {
        let mut input = Input {
            zugang: receipt.into(),
            mod_kosten: "6000".into(),
            flaeche: "72,5".into(),
            ..Input::default()
        };
        change(&mut input);
        let date = |text| Date::parse(text).unwrap();
        Earlier::new(5, (date(receipt), date(effective)), true, increase, &input)
    }

    /// 10.000 € nur für diese Wohnung, ohne Drittmittel
    fn run_costs(contract: &Contract, change: impl FnOnce(&mut Input)) -> Outcome {
        let mut input = sample::input(Kind::Modernization);
        input.mod_kosten = "10000".into();
        input.mod_instandhaltung.clear();
        input.mod_drittmittel.clear();
        input.mod_flaeche_gesamt.clear();
        change(&mut input);
        evaluate(Kind::Modernization, &input, contract, &sample::sender())
    }

    fn simplify(input: &mut Input) {
        input.mod_vereinfacht = "ja".into();
        input.mod_ankuendigung_vereinfacht = "ja".into();
    }

    fn increase(outcome: &Outcome) -> i64 {
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.as_ref().expect("Entwurf");
        draft.new_base - draft.old_base
    }

    #[test]
    fn saved_modernization_letters_stay_the_same() {
        // Gespeichert vor 0.24, ohne die neuen Felder: 60.000 − 12.000 − 6.000 = 42.000 €,
        // davon 72,5 / 300 m² = 10.150 €, 8 % = 812 € = 67,67 € im Monat
        let mut saved = serde_json::to_value(sample::input(Kind::Modernization)).unwrap();
        let fields = saved.as_object_mut().unwrap();
        for field in [
            "mod_vereinfacht",
            "mod_heizung",
            "mod_fossil",
            "mod_wp_ohne_nachweis",
            "mod_ankuendigung_vereinfacht",
            "mod_angekuendigt_am",
            "mod_frueher",
            "mod_ausnahme",
        ] {
            assert!(fields.remove(field).is_some(), "{field}");
        }
        let input = Input::from_json(saved);
        let contract = sample::contract();
        let outcome = evaluate(Kind::Modernization, &input, &contract, &sample::sender());
        assert_eq!(increase(&outcome), 6_767);
        // Nur der Hinweis auf die Sollmiete ab 06/2027
        assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.effective.iso(), "2027-03-01");
        assert_eq!(draft.note, "Modernisierung: Wärmedämmung der Fassade");
        let context = &draft.context["modernisierung"];
        assert_eq!(context["instandhaltung"], 1_200_000);
        // Die allgemeine Grenze: 72,5 m² × 3 €
        assert_eq!(context["kappung"], 21_750);
    }

    #[test]
    fn simplified_procedure() {
        let contract = sample::contract();
        // 10.000 € − 30 % = 7.000 €, 8 % = 46,67 € im Monat
        let outcome = run_costs(&contract, simplify);
        assert_eq!(increase(&outcome), 4_667);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.effective.iso(), "2027-03-01");
        assert_eq!(draft.context["modernisierung"]["kostengrenze"], 1_000_000);
        // Ein Cent zu viel
        let outcome = run_costs(&contract, |input| {
            simplify(input);
            input.mod_kosten = "10000,01".into();
        });
        assert!(
            outcome.errors[0].contains("10.000,00"),
            "{:?}",
            outcome.errors
        );
        // Die Ankündigung nennt das Verfahren nicht: sechs Monate später
        let outcome = run_costs(&contract, |input| input.mod_vereinfacht = "ja".into());
        assert_eq!(increase(&outcome), 4_667);
        assert_eq!(outcome.draft.unwrap().effective.iso(), "2027-09-01");
    }

    #[test]
    fn reform_raises_the_simplified_limit() {
        let mut contract = sample::contract();
        // Zugang des Schreibens am 19.12.2026
        let with = |contract: &Contract, costs: &str, announced: &str| {
            run_costs(contract, |input| {
                simplify(input);
                input.mod_kosten = costs.into();
                input.mod_angekuendigt_am = announced.into();
            })
        };
        let error = |outcome: Outcome, text: &str| {
            assert!(
                outcome.errors.iter().any(|error| error.contains(text)),
                "{:?}",
                outcome.errors
            );
        };
        // Noch nicht in Kraft
        error(with(&contract, "20000", ""), "Tag nach der Verkündung");
        contract.reform = Date::parse("2027-02-10");
        error(with(&contract, "20000", ""), "gilt ab 10.02.2027");
        // In Kraft: Es zählt der Zugang der Ankündigung
        contract.reform = Date::parse("2026-10-01");
        // 20.000 € − 30 % = 14.000 €, 8 % = 1.120 € = 93,33 € im Monat
        let outcome = with(&contract, "20000", "2026-10-01");
        assert_eq!(increase(&outcome), 9_333);
        let context = outcome.draft.unwrap().context;
        assert_eq!(context["modernisierung"]["kostengrenze"], 2_000_000);
        error(with(&contract, "20000,01", "2026-10-01"), "20.000,00");
        error(with(&contract, "20000", "2026-09-30"), "vor dem 01.10.2026");
        assert_eq!(increase(&with(&contract, "10000", "2026-09-30")), 4_667);
        error(with(&contract, "10000", ""), "wann der Mieter");
        error(
            with(&contract, "10000", "31.02.2026"),
            "kein gültiges Datum",
        );
        // Nicht angekündigt: neue Grenze, sechs Monate später
        let outcome = run_costs(&contract, |input| {
            simplify(input);
            input.mod_kosten = "20000".into();
            input.mod_angekuendigt.clear();
        });
        assert_eq!(increase(&outcome), 9_333);
        assert_eq!(outcome.draft.unwrap().effective.iso(), "2027-09-01");
        // Frühere Kosten mindern die neue Grenze
        contract.modernizations = vec![earlier("2023-03-10", "2023-06-01", 3_000, |_| {})];
        error(with(&contract, "14001", "2026-10-01"), "14.000,00");
        assert_eq!(increase(&with(&contract, "14000", "2026-10-01")), 6_533);
    }

    #[test]
    fn termination_right_for_funded_heating_since_the_reform() {
        let mut contract = sample::contract();
        let right = |contract: &Contract, heating: &str| {
            let outcome = run_costs(contract, |input| {
                input.mod_heizung = heating.into();
                input.mod_drittmittel = "1000".into();
            });
            outcome.draft.unwrap().context["modernisierung"]["kuendigungsrecht"] == true
        };
        assert!(right(&contract, "ohne"));
        assert!(!right(&contract, "foerderung"));
        contract.reform = Date::parse("2026-12-19");
        assert!(right(&contract, "foerderung"));
        contract.reform = Date::parse("2026-12-20");
        assert!(!right(&contract, "foerderung"));
    }

    #[test]
    fn earlier_costs_reduce_the_simplified_limit() {
        let mut contract = sample::contract();
        // 6.000 € seit 06/2023: noch 4.000 €
        contract.modernizations = vec![earlier("2023-03-10", "2023-06-01", 3_000, |_| {})];
        let with = |contract: &Contract, costs: &str| {
            run_costs(contract, |input| {
                simplify(input);
                input.mod_kosten = costs.into();
            })
        };
        // 4.000 € − 30 % = 2.800 €, 8 % = 224 € = 18,67 €
        assert_eq!(increase(&with(&contract, "4000")), 1_867);
        let outcome = with(&contract, "4001");
        assert!(
            outcome.errors[0].contains("4.000,00"),
            "{:?}",
            outcome.errors
        );
        // Das Schreiben, das gerade bearbeitet wird, zählt nicht
        contract.letter_id = Some(5);
        assert_eq!(increase(&with(&contract, "10000")), 4_667);
        contract.letter_id = None;
        // Nicht verschickt: zählt nicht, aber mit Hinweis
        contract.modernizations[0].sent = false;
        let outcome = with(&contract, "10000");
        assert_eq!(increase(&outcome), 4_667);
        assert!(
            outcome
                .warnings
                .iter()
                .any(|text| text.contains("zählt hier nicht"))
        );
        // Länger als fünf Jahre her
        contract.modernizations = vec![earlier("2021-08-10", "2021-11-01", 3_000, |_| {})];
        assert_eq!(increase(&with(&contract, "10000")), 4_667);

        // Hinterlegte Erhöhung ohne Schreiben: Kosten angeben
        contract.modernizations.clear();
        contract.history.amounts[1].reason = "modernization".into();
        let outcome = with(&contract, "4000");
        assert!(
            outcome.errors[0].contains("06/2023"),
            "{:?}",
            outcome.errors
        );
        let outcome = run_costs(&contract, |input| {
            simplify(input);
            input.mod_kosten = "4000".into();
            input.mod_frueher = "6000".into();
        });
        assert_eq!(increase(&outcome), 1_867);
    }

    #[test]
    fn simplified_procedure_blocks_others_for_five_years() {
        let mut contract = sample::contract();
        // Zugang des neuen Schreibens am 19.12.2026
        contract.modernizations = vec![earlier("2021-12-19", "2022-03-01", 3_000, simplify)];
        let outcome = run_costs(&contract, |_| {});
        assert!(
            outcome.errors[0].contains("19.12.2026"),
            "{:?}",
            outcome.errors
        );
        assert!(outcome.draft.is_none());
        let outcome = run_costs(&contract, |input| {
            input.mod_heizung = "foerderung".into();
            input.mod_drittmittel = "1000".into();
        });
        assert!(
            outcome.errors[0].contains("gesperrt"),
            "{:?}",
            outcome.errors
        );
        // Ausnahmen
        for exception in ["pflicht", "weg"] {
            let outcome = run_costs(&contract, |input| input.mod_ausnahme = exception.into());
            assert_eq!(increase(&outcome), 6_667, "{exception}");
        }
        // Das vereinfachte Verfahren selbst bleibt bis zur Kostengrenze möglich
        let outcome = run_costs(&contract, |input| {
            simplify(input);
            input.mod_kosten = "4000".into();
        });
        assert_eq!(increase(&outcome), 1_867);
        // Einen Tag später ist die Sperre vorbei
        contract.modernizations = vec![earlier("2021-12-18", "2022-03-01", 3_000, simplify)];
        assert_eq!(increase(&run_costs(&contract, |_| {})), 6_667);
        // Beschluss der Eigentümer: frühestens zwei Jahre danach
        contract.modernizations = vec![earlier("2025-01-10", "2025-04-01", 3_000, simplify)];
        let outcome = run_costs(&contract, |input| input.mod_ausnahme = "weg".into());
        assert!(
            outcome.errors[0].contains("10.01.2027"),
            "{:?}",
            outcome.errors
        );
    }

    #[test]
    fn heating_procedures_and_caps() {
        let mut contract = sample::contract();
        let heating = |input: &mut Input| {
            input.mod_heizung = "foerderung".into();
            input.mod_drittmittel = "4000".into();
        };
        // 10.000 € − 15 % − 4.000 € = 4.500 €, 10 % = 450 € = 37,50 €; höchstens 0,50 € ×
        // 72,5 m² = 36,25 €
        let outcome = run_costs(&contract, heating);
        assert_eq!(increase(&outcome), 3_625);
        let draft = outcome.draft.unwrap();
        let context = &draft.context["modernisierung"];
        assert_eq!(context["monatlich"], 3_750);
        assert_eq!(
            (&context["kappung"], &context["kappung_qm"]),
            (&json!(3_625), &json!(50))
        );
        assert_eq!(context["gekappt"], true);
        // Unter der Grenze: 10.000 € − 1.500 € − 6.000 € = 2.500 € → 20,83 €
        let cheap = |input: &mut Input| {
            input.mod_heizung = "foerderung".into();
            input.mod_drittmittel = "6000".into();
        };
        assert_eq!(increase(&run_costs(&contract, cheap)), 2_083);
        // Wärmepumpe ohne Nachweis: die Hälfte
        let outcome = run_costs(&contract, |input| {
            cheap(input);
            input.mod_wp_ohne_nachweis = "ja".into();
        });
        assert_eq!(increase(&outcome), 1_042);
        // Vereinfacht nach § 559e Abs. 4: 10.000 € − 30 % − 6.000 € = 1.000 € → 8,33 €
        let outcome = run_costs(&contract, |input| {
            simplify(input);
            cheap(input);
        });
        assert_eq!(increase(&outcome), 833);
        // Ohne Förderung: § 559 mit 8 %, aber auch 0,50 € je m²
        let outcome = run_costs(&contract, |input| input.mod_heizung = "ohne".into());
        assert_eq!(increase(&outcome), 3_625);
        let outcome = run_costs(&contract, |input| input.mod_heizung = "foerderung".into());
        assert!(
            outcome.errors[0].contains("Drittmittel"),
            "{:?}",
            outcome.errors
        );
        // Angekündigt war die gekappte Erhöhung: keine Verzögerung
        let outcome = run_costs(&contract, |input| {
            input.mod_heizung = "ohne".into();
            input.mod_angekuendigt_betrag = "36,25".into();
        });
        assert_eq!(outcome.draft.unwrap().effective.iso(), "2027-03-01");

        // Frühere Heizung mit 20 € im Monat: noch 16,25 €
        let mut before = earlier("2023-03-10", "2023-06-01", 2_000, |input| {
            input.mod_heizung = "ohne".into();
        });
        contract.modernizations = vec![before.clone()];
        assert_eq!(increase(&run_costs(&contract, heating)), 1_625);
        // Länger als sechs Jahre her
        before.effective = Date::parse("2021-03-01").unwrap();
        contract.modernizations = vec![before];
        assert_eq!(increase(&run_costs(&contract, heating)), 3_625);

        // Die allgemeine Grenze gilt daneben: 72,5 m² × 3 € = 217,50 €, davon 200 € verbraucht
        contract.modernizations.clear();
        contract.history.amounts[1].base = 85_000;
        contract.history.amounts[1].reason = "modernization".into();
        contract.history.amounts[2].base = 85_000;
        let outcome = run_costs(&contract, heating);
        assert_eq!(increase(&outcome), 1_750);
        assert_eq!(
            outcome.draft.unwrap().context["modernisierung"]["kappung_qm"],
            300
        );
    }

    #[test]
    fn old_templates_must_name_the_procedure() {
        let contract = sample::contract();
        let simplified = run_costs(&contract, simplify).draft.unwrap().context;
        let plain = run_costs(&contract, |_| {}).draft.unwrap().context;
        let check =
            |context, tex| missing_explanation("modernisierung.tex", context, tex).is_some();
        assert!(check(&simplified, "§~559 BGB"));
        assert!(!check(&simplified, "§~559c BGB"));
        assert!(!check(&plain, "§~559 BGB"));
    }

    #[test]
    fn modernization_only_for_standard_contracts() {
        let offered = |term: &str| {
            Kind::choices(term)
                .iter()
                .any(|(slug, ..)| *slug == "modernisierung")
        };
        assert!(offered("standard"));
        assert!(!offered("index"));
        assert!(!offered("graduated"));
        assert!(!Kind::Modernization.allowed("index"));
        // Andere unpassende Arten bleiben ausgegraut sichtbar
        assert!(
            Kind::choices("index")
                .iter()
                .any(|(slug, _, allowed)| *slug == "vergleich" && !allowed)
        );
        // Auch serverseitig abgelehnt, z. B. bei einem älteren Schreiben
        for kind in ["index", "graduated"] {
            let mut contract = sample::contract();
            contract.history.terms = vec![legal::Term {
                kind: kind.into(),
                from: Date::parse("2022-01-01").unwrap(),
                until: None,
            }];
            let input = sample::input(Kind::Modernization);
            let outcome = evaluate(Kind::Modernization, &input, &contract, &sample::sender());
            assert!(!outcome.errors.is_empty(), "{kind}");
            assert!(outcome.draft.is_none(), "{kind}");
        }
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
    fn graduated_offers_future_and_last_steps() {
        let steps: Vec<(String, i64, i64)> = graduated_steps(&sample::contract())
            .into_iter()
            .map(|(from, base, before)| (from.iso_month(), base, before))
            .collect();
        assert_eq!(
            steps,
            [
                ("2023-06".to_owned(), 68_000, 65_000),
                ("2027-06".to_owned(), 72_000, 68_000)
            ]
        );
        // Die Kaltmiete der hinterlegten Stufe gilt, nicht die eingetragene
        let outcome = run(Kind::Graduated, |input| input.neue_kaltmiete = "999".into());
        assert_eq!(outcome.draft.unwrap().new_base, 72_000);
    }

    #[test]
    fn index_waits_and_calculates() {
        let outcome = run(Kind::Index, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        // Zugang 19.12.2026 → ab 01.02.2027; 680 × 123,6 / 117,4 = 715,91
        assert_eq!(draft.effective.iso(), "2027-02-01");
        assert_eq!(draft.new_base, 71_591);
        // „Neue Miete ab“ und „Neue Kaltmiete“ ergeben sich, Eingaben zählen nicht
        let outcome = run(Kind::Index, |input| {
            input.ab = "2027-01".into();
            input.neue_kaltmiete = "690".into();
        });
        let draft = outcome.draft.unwrap();
        assert_eq!(
            (draft.effective.iso(), draft.new_base),
            ("2027-02-01".into(), 71_591)
        );
        let preview = index_preview(&sample::input(Kind::Index), &sample::contract());
        assert_eq!(
            (
                preview.effective.as_str(),
                preview.new_base.as_str(),
                preview.percent.as_str()
            ),
            ("02/2027", "715,91\u{a0}€", "+5,28 %")
        );
        // Gesunkener Index: die Miete sinkt genau mit dem Index
        let outcome = run(Kind::Index, |input| input.index_neu = "115,0".into());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.expect("Entwurf");
        assert!(draft.new_base < draft.old_base);
        assert_eq!(draft.context["index"]["gesunken"], true);
        let outcome = run(Kind::Index, |input| input.index_neu = "117,4".into());
        assert!(outcome.errors[0].contains("unverändert"));
    }

    #[test]
    fn index_above_three_percent_counts_half_since_the_reform() {
        let input = sample::input(Kind::Index);
        let run = |change: &dyn Fn(&mut Contract)| {
            let mut contract = sample::limited_contract();
            change(&mut contract);
            let outcome = evaluate(Kind::Index, &input, &contract, &sample::sender());
            (outcome, index_preview(&input, &contract))
        };
        // Nur im zweiten Jahr über 3 %: 5 % zählen als 4 %.
        // 680 × 118,6 / 117,4 × 1,04 × 123,6 / 124,53 = 709,09
        let (outcome, preview) = run(&|_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.new_base, 70_909);
        assert_eq!(preview.new_base, "709,09\u{a0}€");
        assert_eq!(
            (preview.percent, preview.counted),
            ("+5,28 %".into(), "+4,28 %".into())
        );
        let index = &draft.context["index"];
        assert_eq!(
            (&index["begrenzt"], &index["zaehlt"]),
            (&json!(true), &json!(428))
        );
        let years: Vec<_> = index["jahre"]
            .as_array()
            .unwrap()
            .iter()
            .map(|year| (year["monate"].as_i64().unwrap(), year["begrenzt"] == true))
            .collect();
        assert_eq!(years, [(12, false), (12, true), (12, false), (8, false)]);
        assert!(
            draft.note.contains("+5,28 %, davon zählt +4,28 %"),
            "{}",
            draft.note
        );

        // Wie bisher: noch nicht in Kraft, Zugang (19.12.2026) davor, anderes Gebiet, Gewerbe
        let unlimited: [&dyn Fn(&mut Contract); 4] = [
            &|contract| contract.reform = None,
            &|contract| contract.reform = Date::parse("2026-12-20"),
            &|contract| contract.reduced_cap = Some(false),
            &|contract| contract.unit_kind = "commercial".into(),
        ];
        for change in unlimited {
            let (outcome, preview) = run(change);
            assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
            assert_eq!(outcome.draft.unwrap().new_base, 71_591);
            assert_eq!((preview.counted, preview.missing), Default::default());
        }

        // Ohne Angabe beim Objekt oder ohne die Werte dazwischen entsteht kein Schreiben
        type Change = fn(&mut Contract);
        let unknown: [(Change, &str); 2] = [
            (
                |contract| contract.reduced_cap = None,
                "Gesenkte Kappungsgrenze",
            ),
            (
                |contract| {
                    let vpi = contract.vpi.as_mut().unwrap();
                    vpi.values.retain(|(month, _)| month.year != 2025);
                },
                "fehlt der amtliche Wert von 03/2025",
            ),
        ];
        for (change, message) in unknown {
            let (outcome, preview) = run(&change);
            assert!(outcome.errors[0].contains(message), "{:?}", outcome.errors);
            assert!(outcome.draft.is_none());
            assert!(preview.missing.contains(message));
            assert_eq!(preview.new_base, "");
        }
        // Zählt jedes Jahr ganz, ist die Angabe unnötig
        let (outcome, _) = run(&|contract| {
            contract.reduced_cap = None;
            contract.vpi.as_mut().unwrap().values[2].1 = 12_100;
        });
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.draft.unwrap().new_base, 71_591);
    }

    #[test]
    fn index_letter_shows_the_limit() {
        let templates =
            common::tex::Templates::new("/nicht/vorhanden".into(), &crate::tex::TEMPLATES);
        for (language, reason, years) in [
            ("de", "Abs.~4", "März 2024 bis März 2025"),
            ("en", "557b(4)", "March 2024 to March 2025"),
        ] {
            for (mut input, contract) in sample::cases(Kind::Index) {
                input.sprache = language.into();
                let limited = contract.reduced_cap == Some(true);
                let outcome = evaluate(Kind::Index, &input, &contract, &sample::sender());
                let context = outcome.draft.unwrap().context;
                let template = Kind::Index.template_in(language);
                let tex = templates.render(&template, &context, None).unwrap();
                assert_eq!(tex.contains(reason), limited, "{tex}");
                assert_eq!(tex.contains(years), limited, "{tex}");
                if let Ok(dir) = std::env::var("TEX_OUT") {
                    std::fs::write(format!("{dir}/begrenzt_{limited}_{template}"), &tex).unwrap();
                }
                // Eine alte eigene Vorlage erklärt die Rechnung nicht
                let old = missing_explanation(&template, &context, "§~557b Abs.~3 BGB");
                assert_eq!(old.is_some(), limited);
                assert_eq!(missing_explanation(&template, &context, &tex), None);
            }
        }
    }

    #[test]
    fn cap_follows_the_property() {
        let mut contract = sample::contract();
        let last = Input {
            kappung: "15".into(),
            ..Input::default()
        };
        let cap = |contract: &Contract, last| {
            Input::prefill(
                Kind::Comparable,
                contract,
                last,
                last.map(|last| (Kind::Comparable, last)),
            )
            .kappung
        };
        assert_eq!(cap(&contract, None), "20");
        assert_eq!(cap(&contract, Some(&last)), "15");
        contract.reduced_cap = Some(false);
        assert_eq!(cap(&contract, Some(&last)), "20");
        contract.reduced_cap = Some(true);
        assert_eq!(cap(&contract, None), "15");
    }

    #[test]
    fn master_data_wins_over_last_letter() {
        let mut contract = sample::contract();
        contract.lease_date = "2021-11-15".into();
        contract.clause = "§ 4 Abs. 2".into();
        let last = Input {
            vertrag_vom: "2020-01-01".into(),
            klausel: "§ 9".into(),
            ..Input::default()
        };
        let input = Input::prefill(
            Kind::Index,
            &contract,
            Some(&last),
            Some((Kind::Index, &last)),
        );
        assert_eq!(input.vertrag_vom, "2021-11-15");
        assert_eq!(input.klausel, "§ 4 Abs. 2");
        let input = Input::prefill(Kind::Comparable, &contract, Some(&last), None);
        assert_eq!(input.vertrag_vom, "2021-11-15");
        assert_eq!(input.klausel, "");
    }

    #[test]
    fn personal_greeting() {
        let mut contract = sample::contract();
        let greeting =
            |contract: &Contract, language: &str| contract.greeting(contract.tone(), language);
        assert_eq!(
            greeting(&contract, "de"),
            "Guten Tag Erika & Max Mustermann,"
        );
        contract.addressees = vec![
            ("Frau".into(), "Erika".into(), "Mustermann".into()),
            ("Herr".into(), "Max".into(), "Mustermann".into()),
        ];
        assert_eq!(
            greeting(&contract, "de"),
            "Sehr geehrte Frau Mustermann, sehr geehrter Herr Mustermann,"
        );
        assert_eq!(
            greeting(&contract, "en"),
            "Dear Ms Mustermann, Dear Mr Mustermann,"
        );
        contract.informal = true;
        assert_eq!(contract.tone(), Tone::Several);
        assert_eq!(greeting(&contract, "de"), "Hallo Erika und Max,");
        contract.informal = false;
        // Die allgemeine Anrede eines früheren Schreibens wird nicht übernommen
        let last = Input {
            anrede: "Sehr geehrte Damen und Herren,".into(),
            ..Input::default()
        };
        let input = Input::prefill(Kind::Index, &contract, Some(&last), None);
        assert!(input.anrede.starts_with("Sehr geehrte Frau"));
    }

    #[test]
    fn language_follows_contract() {
        let mut contract = sample::contract();
        let last = Input {
            anrede: "Sehr geehrte Frau Muster,".into(),
            mietsache: "Wohnung 3".into(),
            ..Input::default()
        };
        let input = Input::prefill(Kind::Index, &contract, Some(&last), None);
        assert_eq!(input.anrede, "Sehr geehrte Frau Muster,");
        contract.language = "en".into();
        let input = Input::prefill(Kind::Index, &contract, Some(&last), None);
        assert_eq!(input.language(), "en");
        assert_eq!(input.anrede, "Dear Erika & Max Mustermann,");
        assert!(
            input.mietsache.starts_with("Apartment"),
            "{}",
            input.mietsache
        );
        assert_eq!(Kind::Index.template_in("en"), "index.en.tex");
    }

    #[test]
    fn tone_follows_contract_and_form() {
        let mut contract = sample::contract();
        contract.addressees = vec![("Frau".into(), "Erika".into(), "Muster".into())];
        contract.informal = true;
        // Die förmliche Anrede des letzten Schreibens passt nicht mehr, die Mietsache schon
        let last = Input {
            anrede: "Sehr geehrte Frau Muster,".into(),
            mietsache: "Wohnung 3".into(),
            ..Input::default()
        };
        let mut input = Input::prefill(Kind::Free, &contract, Some(&last), None);
        assert_eq!(input.tone(), Tone::Single);
        assert_eq!(
            (input.anrede.as_str(), input.gruss.as_str()),
            ("Hallo Erika,", "Viele Grüße")
        );
        assert_eq!(input.mietsache, "Wohnung 3");
        // Eine selbst geschriebene aus einem persönlichen Schreiben bleibt
        let last = Input {
            anrede: "Liebe Erika,".into(),
            ansprache: "du".into(),
            ..Input::default()
        };
        let next = Input::prefill(Kind::Comparable, &contract, Some(&last), None);
        assert_eq!(next.anrede, "Liebe Erika,");

        // Im Formular gewechselt
        input.sprache = "en".into();
        input.follow_tone(&contract);
        assert_eq!(
            (input.anrede.as_str(), input.gruss.as_str()),
            ("Dear Erika,", "Kind regards")
        );
        input.sprache = "de".into();
        input.ansprache = "sie".into();
        input.follow_tone(&contract);
        assert_eq!(
            (input.anrede.as_str(), input.gruss.as_str()),
            ("Sehr geehrte Frau Muster,", "Mit freundlichen Grüßen")
        );
        input.anrede = "Liebe Frau Muster,".into();
        input.gruss = "Herzlich".into();
        input.follow_tone(&contract);
        assert_eq!(
            (input.anrede.as_str(), input.gruss.as_str()),
            ("Liebe Frau Muster,", "Herzlich")
        );
    }

    /// Nach dem Briefkopf: kein „Sie“ in persönlichen Schreiben, kein „du“ in förmlichen
    #[test]
    fn letters_keep_to_one_tone() {
        let templates =
            common::tex::Templates::new("/nicht/vorhanden".into(), &crate::tex::TEMPLATES);
        let words = |tex: &str| -> Vec<String> {
            let body = tex.split_once(r"\opening").unwrap().1;
            // Sätze über die Miete oder die Vorauszahlung: „Sie“ ist dort niemand
            let body = body
                .replace("unberührt: Sie ist", "")
                .replace("(Indexmiete). Sie beträgt", "");
            body.split(|c: char| !c.is_alphabetic())
                .map(str::to_owned)
                .collect()
        };
        let formal = ["Sie", "Ihnen", "Ihr", "Ihre", "Ihren", "Ihrem", "Ihrer"];
        let single = [
            "du", "dich", "dir", "dein", "deine", "deiner", "Du", "Dein", "Deine",
        ];
        let several = [
            "ihr", "euch", "euer", "eure", "eurer", "Ihr", "Euer", "Eure",
        ];
        for kind in Kind::ALL {
            for (input, mut contract) in sample::cases(kind) {
                contract.addressees = vec![
                    ("Frau".into(), "Erika".into(), "Mustermann".into()),
                    ("Herr".into(), "Max".into(), "Mustermann".into()),
                ];
                for tone in Tone::ALL {
                    let mut input = Input {
                        ansprache: tone.code().into(),
                        anrede: contract.greeting(Tone::Formal, "de"),
                        freitext: "Ein Text ohne Anrede".into(),
                        ..input.clone()
                    };
                    input.follow_tone(&contract);
                    let outcome = evaluate(kind, &input, &contract, &sample::sender());
                    let context = outcome.draft.unwrap().context;
                    let tex = templates.render(kind.template(), &context, None).unwrap();
                    let words = words(&tex);
                    let found = |list: &[&str]| -> Vec<String> {
                        let found = words.iter().filter(|word| list.contains(&word.as_str()));
                        found.cloned().collect()
                    };
                    let expected = tone.pick(
                        "Sehr geehrte Frau Mustermann, sehr geehrter Herr Mustermann,",
                        "Hallo Erika und Max,",
                        "Hallo Erika und Max,",
                    );
                    assert!(tex.contains(expected), "{kind:?}");
                    assert!(tex.contains(tone.closing("de")), "{kind:?}");
                    let wrong: Vec<String> = match tone {
                        Tone::Formal => [found(&single), found(&["euch", "euer", "eure"])],
                        Tone::Single => [found(&formal), found(&several)],
                        Tone::Several => [found(&formal[..2]), found(&single)],
                    }
                    .concat();
                    assert!(wrong.is_empty(), "{kind:?} {tone:?}: {wrong:?}");
                    if kind != Kind::Free {
                        let own = match tone {
                            Tone::Formal => found(&formal),
                            Tone::Single => found(&single),
                            Tone::Several => found(&several),
                        };
                        assert!(!own.is_empty(), "{kind:?} {tone:?}");
                    }
                }
            }
        }
    }

    /// Ein Vermieter schreibt „ich“, mehrere schreiben „wir“, nie beides in einem Schreiben
    #[test]
    fn letters_keep_to_one_person() {
        let templates =
            common::tex::Templates::new("/nicht/vorhanden".into(), &crate::tex::TEMPLATES);
        let singular = [
            "ich", "Ich", "mich", "mir", "mein", "meine", "meinem", "meinen", "I", "me", "my", "My",
        ];
        let plural = [
            "wir", "Wir", "uns", "unser", "unsere", "unserem", "unseren", "we", "We", "us", "our",
            "Our",
        ];
        for kind in Kind::ALL {
            for (input, contract) in sample::cases(kind) {
                for (language, several) in
                    [("de", false), ("de", true), ("en", false), ("en", true)]
                {
                    let input = Input {
                        sprache: language.into(),
                        freitext: "Text".into(),
                        ..input.clone()
                    };
                    let mut sender = sample::sender();
                    sender.plural = several;
                    let context = evaluate(kind, &input, &contract, &sender)
                        .draft
                        .unwrap()
                        .context;
                    let tex = templates
                        .render(&kind.template_in(language), &context, None)
                        .unwrap();
                    // Die Zustimmung auf dem Rückblatt unterschreiben die Mieter
                    let body = tex
                        .split_once(r"\opening")
                        .unwrap()
                        .1
                        .replace("stimme ich zu / stimmen wir zu", "")
                        .replace("I / we consent", "");
                    let wrong = if several { &singular } else { &plural };
                    let found: Vec<&str> = body
                        .split(|c: char| !c.is_alphabetic())
                        .filter(|word| wrong.contains(word))
                        .collect();
                    assert!(
                        found.is_empty(),
                        "{kind:?} {language}, mehrere: {several}: {found:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn index_uses_reference_and_official_values() {
        let mut contract = sample::contract();
        contract.vpi = Some(crate::vpi::sample::vpi());
        contract.history.amounts[1].index_month = Date::parse_month("2023-03");
        let prefilled = Input::prefill(Kind::Index, &contract, None, None);
        assert_eq!(prefilled.index_basis, "2020");
        assert_eq!(
            (
                prefilled.index_alt_monat.as_str(),
                prefilled.index_alt.as_str()
            ),
            ("2023-03", "117,4")
        );
        assert_eq!(
            (
                prefilled.index_neu_monat.as_str(),
                prefilled.index_neu.as_str()
            ),
            ("2026-11", "123,6")
        );

        let check = |change: &dyn Fn(&mut Input)| {
            let mut input = sample::input(Kind::Index);
            input.index_alt = String::new();
            input.index_neu = String::new();
            change(&mut input);
            evaluate(Kind::Index, &input, &contract, &sample::sender())
        };
        // Leere Felder: die amtlichen Werte, 680 × 123,6 / 117,4 = 715,91
        let outcome = check(&|_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let about_index =
            |warnings: &[String], text: &str| warnings.iter().any(|warning| warning.contains(text));
        assert!(
            !about_index(&outcome.warnings, "Index"),
            "{:?}",
            outcome.warnings
        );
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.new_base, 71_591);
        let input = sample::input(Kind::Index);
        let entries = draft.entries(Kind::Index, &input, &contract.history);
        assert_eq!(entries.amounts[0].index_month, Date::parse_month("2026-11"));

        let outcome = check(&|input| input.index_alt = "117,0".into());
        assert!(about_index(
            &outcome.warnings,
            "amtliche Wert für 03/2023 ist 117,4"
        ));
        let outcome = check(&|input| input.index_alt_monat = "2024-01".into());
        assert!(outcome.errors[0].contains("keinen amtlichen Wert"));
        assert!(about_index(&outcome.warnings, "auf dem Index von 03/2023"));
    }

    #[test]
    fn comparable_takes_maximum_or_percent() {
        // Ohne Angabe die höchste: Vergleichsmiete 710,50 unter Kappungsgrenze 768
        let outcome = run(Kind::Comparable, |input| input.neue_kaltmiete.clear());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.draft.unwrap().new_base, 71_050 + 4_000);
        // 5 % auf 640 → 672
        let outcome = run(Kind::Comparable, |input| {
            input.neue_kaltmiete.clear();
            input.prozent = "5".into();
        });
        assert_eq!(outcome.draft.unwrap().new_base, 67_200 + 4_000);
        // 4,6875 % auf 640 → 670
        let outcome = run(Kind::Comparable, |input| {
            input.neue_kaltmiete.clear();
            input.prozent = "4,6875".into();
        });
        assert_eq!(outcome.draft.unwrap().new_base, 67_000 + 4_000);
        // Modernisierung 2025 (+20 €) erhöht die Kappungsgrenze: 640 × 1,2 + 20 = 788
        let mut contract = sample::contract();
        let mut modernized = contract.history.amounts[2].clone();
        modernized.from = Date::parse("2025-01-01").unwrap();
        modernized.base = 70_000;
        modernized.reason = "modernization".into();
        contract.history.amounts.insert(3, modernized);
        let mut input = sample::input(Kind::Comparable);
        input.neue_kaltmiete.clear();
        input.vergleichsmiete = "12".into();
        input.spanne_bis = "12".into();
        let outcome = evaluate(Kind::Comparable, &input, &contract, &sample::sender());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.draft.unwrap().new_base, 78_800 + 4_000);
        assert!(
            outcome
                .limits
                .unwrap()
                .cap
                .contains("20,00\u{a0}€ Modernisierung")
        );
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
    fn graduated_agreement_checks_steps() {
        let outcome = run(Kind::GraduatedAgreement, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.effective.iso(), "2027-03-01");
        assert_eq!((draft.old_base, draft.new_base), (68_000, 70_000));
        let stages = &draft.context["staffel"]["stufen"];
        assert_eq!(stages[2]["kaltmiete"], 74_500);
        assert_eq!(stages[1]["erhoehung"], 2_000);
        let contract = sample::contract();
        let entries = draft.entries(
            Kind::GraduatedAgreement,
            &sample::input(Kind::GraduatedAgreement),
            &contract.history,
        );
        assert_eq!(entries.amounts.len(), 3);
        let term = entries.term.unwrap();
        assert_eq!(
            (term.kind, term.until.map(Date::iso)),
            ("graduated", Some("2030-02-01".into()))
        );
        // Weniger als ein Jahr zwischen zwei Stufen
        let outcome = run(Kind::GraduatedAgreement, |input| {
            input.stufen = steps::from_lines("2027-03 700\n2027-12 720");
        });
        assert!(
            outcome
                .errors
                .iter()
                .any(|e| e.contains("weniger als ein Jahr"))
        );
        let outcome = run(Kind::GraduatedAgreement, |input| {
            input.stufen = steps::from_lines("März 700");
        });
        assert!(outcome.errors[0].contains("Monat"));
    }

    #[test]
    fn index_agreement_records_term() {
        let outcome = run(Kind::IndexAgreement, |_| {});
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.new_base, draft.old_base);
        // Letzte Änderung 06/2023: erste Anpassung schon mit Beginn möglich
        assert_eq!(draft.context["index"]["erste_anpassung"], "2027-02-01");
        let contract = sample::contract();
        let entries = draft.entries(
            Kind::IndexAgreement,
            &sample::input(Kind::IndexAgreement),
            &contract.history,
        );
        assert!(entries.amounts.is_empty());
        assert_eq!(entries.term.unwrap().kind, "index");
    }

    /// Meldung und die Eingabe, die sie auslöst
    type Case = (Kind, &'static str, fn(&mut Input));

    #[test]
    fn explains_wrong_inputs() {
        use Kind::{
            Comparable, Free, Graduated, GraduatedAgreement, Index, IndexAgreement, Modernization,
        };
        // Zugang 19.12.2026, bisher 680 € seit 06/2023, Stufe ab 06/2027
        let cases: &[Case] = &[
            (Comparable, "Empfänger fehlt.", |i| i.empfaenger.clear()),
            (Comparable, "mehr als 8 Zeilen", |i| {
                i.empfaenger = "Zeile\n".repeat(9);
            }),
            (Comparable, "nicht vor dem Datum des Schreibens", |i| {
                i.zugang = "2026-12-01".into();
            }),
            (Comparable, "Zugang beim Mieter fehlt.", |i| {
                i.zugang.clear()
            }),
            (IndexAgreement, "Vereinbarung ab fehlt.", |i| i.ab.clear()),
            (
                IndexAgreement,
                "„2027-13“ ist kein gültiger Monat",
                |i| {
                    i.ab = "2027-13".into();
                },
            ),
            (Comparable, "Wohnfläche muss größer als 0 sein.", |i| {
                i.flaeche = "0".into();
            }),
            (Comparable, "Wohnfläche: ", |i| i.flaeche = "viel".into()),
            (Comparable, "frühestens ab 01.03.2027 (§ 558b", |i| {
                i.ab = "2027-02".into();
            }),
            (Modernization, "frühestens ab 01.03.2027 (§ 559b", |i| {
                i.ab = "2027-02".into();
            }),
            (Modernization, "sechs Monate später ohne", |i| {
                i.mod_angekuendigt.clear();
                i.ab = "2027-03".into();
            }),
            (
                Graduated,
                "Das Mietverhältnis beginnt erst 01/2022.",
                |i| {
                    i.ab = "2021-05".into();
                },
            ),
            (Graduated, "Neue Kaltmiete fehlt.", |i| {
                i.ab = "2028-01".into();
                i.neue_kaltmiete.clear();
            }),
            (Free, "Der Betreff hat mehr als 200 Zeichen.", |i| {
                i.betreff = "x".repeat(201);
            }),
            (Free, "Datum des Schreibens fehlt.", |i| i.datum.clear()),
            (Index, "Der neue Indexwert muss aus einem späteren", |i| {
                i.index_neu_monat = "2023-01".into();
            }),
            (Comparable, "Unveränderter Teil: ", |i| {
                i.zuschlag = "viel".into();
            }),
            (Comparable, "kleiner sein als die Kaltmiete.", |i| {
                i.zuschlag = "700".into();
            }),
            (Comparable, "Wofür ist der unveränderte Teil", |i| {
                i.zuschlag_text.clear();
            }),
            (Comparable, "Kappungsgrenze: 15 oder 20 %.", |i| {
                i.kappung = "25".into();
            }),
            (
                Comparable,
                "Erhöhung in %: -1 darf nicht negativ sein.",
                |i| {
                    i.prozent = "-1".into();
                },
            ),
            (Comparable, "Erhöhung in % muss größer als 0", |i| {
                i.prozent = "0".into();
            }),
            (Comparable, "höher sein als bisher (640,00", |i| {
                i.neue_kaltmiete = "600".into();
            }),
            (
                Comparable,
                "Die Spanne des Mietspiegels ist verdreht.",
                |i| {
                    i.spanne_von = "11".into();
                },
            ),
            (
                Comparable,
                "liegt über der Spanne des Mietspiegels.",
                |i| {
                    i.vergleichsmiete = "11".into();
                },
            ),
            (Comparable, "Sachverständiger fehlt.", |i| {
                i.begruendung = "gutachten".into();
            }),
            (Comparable, "Name der Mietdatenbank fehlt.", |i| {
                i.begruendung = "datenbank".into();
            }),
            (Comparable, "Begründung fehlt.", |i| i.begruendung.clear()),
            (GraduatedAgreement, "Mindestens eine Stufe", |i| {
                i.stufen.clear();
                i.ab = "2027-03".into();
            }),
            (GraduatedAgreement, "liegt vor dem Beginn", |i| {
                i.ab = "2027-08".into();
            }),
            (GraduatedAgreement, "nach Monat aufsteigend", |i| {
                i.stufen = steps::from_lines("2028-03 700\n2027-03 720");
            }),
            (
                GraduatedAgreement,
                "Staffel endet vor ihrer letzten Stufe",
                |i| {
                    i.laufzeit_bis = "2028-01".into();
                },
            ),
            (IndexAgreement, "aus einem Monat vor dem Beginn", |i| {
                i.index_alt_monat = "2027-03".into();
            }),
            (
                Modernization,
                "Instandhaltungsanteil: -5 darf nicht negativ sein.",
                |i| {
                    i.mod_instandhaltung = "-5".into();
                },
            ),
            (Modernization, "Drittmittel: ", |i| {
                i.mod_drittmittel = "viel".into();
            }),
            (
                Modernization,
                "Ankündigung liegt nach dem Abschluss",
                |i| {
                    simplify(i);
                    i.mod_angekuendigt_am = "2026-11-01".into();
                },
            ),
            (Modernization, "Bitte die durchgeführten Maßnahmen", |i| {
                i.mod_massnahmen.clear();
            }),
            (Modernization, "erst nach Abschluss der Maßnahmen", |i| {
                i.mod_abschluss = "2027-01-10".into();
            }),
            (Modernization, "Kosten der Maßnahmen fehlt.", |i| {
                i.mod_kosten.clear();
            }),
            (Modernization, "kleiner als die dieser Wohnung.", |i| {
                i.mod_flaeche_gesamt = "50".into();
            }),
            (Modernization, "höher als die Kosten insgesamt.", |i| {
                i.mod_heizung = "foerderung".into();
                i.mod_fossil = "70000".into();
            }),
            (Modernization, "bleiben keine Kosten.", |i| {
                i.mod_instandhaltung = "60000".into();
            }),
            // 42.000 € × 72,5 / 300 m², davon 8 % im Jahr
            (Modernization, "Höchstens 67,67\u{a0}€ im Monat", |i| {
                i.mod_erhoehung = "70".into();
            }),
        ];
        for (kind, message, change) in cases {
            let outcome = run(*kind, change);
            let found = outcome.errors.iter().any(|error| error.contains(message));
            assert!(found, "{kind:?}: „{message}“ fehlt in {:?}", outcome.errors);
            assert!(outcome.draft.is_none());
        }
    }

    #[test]
    fn warns_of_unusual_inputs() {
        use Kind::{GraduatedAgreement, Index, IndexAgreement, Modernization};
        let cases: &[Case] = &[
            (
                Index,
                "Üblich ist der zuletzt veröffentlichte Monat.",
                |i| {
                    i.index_neu_monat = "2026-05".into();
                },
            ),
            (
                IndexAgreement,
                "Üblich ist der zuletzt veröffentlichte",
                |i| {
                    i.index_alt_monat = "2026-05".into();
                },
            ),
            (GraduatedAgreement, "Ab 03/2028 sinkt die Miete.", |i| {
                i.stufen = steps::from_lines("2027-03 700\n2028-03 690");
            }),
            (Modernization, "Kein Erhaltungsanteil für die Gas-", |i| {
                i.mod_heizung = "foerderung".into();
                i.mod_fossil = "5000".into();
                i.mod_instandhaltung.clear();
            }),
            (
                Modernization,
                "mehr als 10 % über der angekündigten",
                |i| {
                    i.mod_angekuendigt_betrag = "50".into();
                    i.mod_erhoehung = "60".into();
                },
            ),
        ];
        for (kind, message, change) in cases {
            let outcome = run(*kind, change);
            let found = outcome.warnings.iter().any(|text| text.contains(message));
            assert!(
                found,
                "{kind:?}: „{message}“ fehlt in {:?}",
                outcome.warnings
            );
            assert!(outcome.draft.is_some(), "{message}: {:?}", outcome.errors);
        }
    }

    /// Vertragsart in der Eingangskontrolle
    fn term(kind: &str, from: &str, until: Option<&str>) -> legal::Term {
        legal::Term {
            kind: kind.into(),
            from: Date::parse(from).unwrap(),
            until: until.and_then(Date::parse),
        }
    }

    #[test]
    fn checks_the_input_against_the_contract() {
        use Kind::{
            Comparable, Graduated, GraduatedAgreement, Index, IndexAgreement, Modernization,
        };
        type Change = fn(&mut Contract);
        /// Ob die Meldung ein Fehler ist oder nur ein Hinweis
        const ERROR: bool = true;
        const HINT: bool = false;
        let cases: &[(Kind, bool, &str, Change)] = &[
            (
                Comparable,
                ERROR,
                "Das Mietverhältnis endet 01/2027",
                |c| {
                    c.history.end = Date::parse("2027-01-01");
                },
            ),
            (Comparable, ERROR, "ist vor 03/2027 keine Sollmiete", |c| {
                c.history.amounts.clear();
            }),
            (
                Comparable,
                ERROR,
                "eine Staffelmiete bis 01/2028 vereinbart",
                |c| {
                    c.history.terms = vec![term("graduated", "2022-01-01", Some("2028-01-01"))];
                },
            ),
            (
                Comparable,
                HINT,
                "sind Staffel- oder Indexmieten vermerkt",
                |c| {
                    c.history.amounts[1].reason = "index".into();
                },
            ),
            (Comparable, HINT, "Sie stützt die Erhöhung nicht.", |c| {
                c.comparables = vec![crate::contract::Comparable {
                    unit_id: 9,
                    line: "Weg 1: Nettokaltmiete 9,00 € je m²".into(),
                    per_square_metre: 900,
                }];
            }),
            (
                Graduated,
                ERROR,
                "Die neue Kaltmiete ist dieselbe wie bisher.",
                |c| {
                    c.history.amounts[3].base = 68_000;
                },
            ),
            (Graduated, HINT, "ist niedriger als die bisherige.", |c| {
                c.history.amounts[3].base = 60_000;
            }),
            (Graduated, HINT, "sind es erst 10 Monate.", |c| {
                c.history.amounts[2].from = Date::parse("2026-08-01").unwrap();
                c.history.amounts[2].base = 69_000;
            }),
            (
                Index,
                ERROR,
                "Für 02/2027 ist eine Staffelmiete als Vertragsart",
                |c| {
                    c.history.terms = vec![term("graduated", "2022-01-01", None)];
                },
            ),
            (
                Index,
                HINT,
                "keine Indexmiete als Vertragsart hinterlegt.",
                |c| {
                    c.history.terms = vec![term("standard", "2022-01-01", None)];
                },
            ),
            (Index, HINT, "sind Staffeln vermerkt.", |c| {
                c.history.amounts[1].reason = "graduated".into();
            }),
            (
                Index,
                ERROR,
                "eine Anpassung gilt frühestens ab 01.06.2027.",
                |c| {
                    c.history.amounts[1].from = Date::parse("2026-06-01").unwrap();
                    c.history.amounts.remove(2);
                },
            ),
            (
                Index,
                HINT,
                "Auf das Basisjahr 2020 lässt sich die Reihe",
                |c| {
                    let mut vpi = crate::vpi::sample::vpi();
                    vpi.base_year = 2015;
                    c.vpi = Some(vpi);
                },
            ),
            (
                GraduatedAgreement,
                HINT,
                "ist schon eine Staffelmiete hinterlegt.",
                |c| {
                    c.history.terms = vec![term("graduated", "2022-01-01", None)];
                },
            ),
            (
                GraduatedAgreement,
                HINT,
                "Die Staffelmiete ersetzt sie",
                |c| {
                    c.history.terms = vec![term("index", "2022-01-01", None)];
                },
            ),
            (
                GraduatedAgreement,
                HINT,
                "Die erste Stufe (03/2027) kommt",
                |c| {
                    c.history.amounts[1].from = Date::parse("2026-06-01").unwrap();
                    c.history.amounts.remove(2);
                },
            ),
            (
                IndexAgreement,
                HINT,
                "ist schon eine Indexmiete hinterlegt.",
                |c| {
                    c.history.terms = vec![term("index", "2022-01-01", None)];
                },
            ),
            (IndexAgreement, HINT, "Die Indexmiete ersetzt sie", |c| {
                c.history.terms = vec![term("graduated", "2022-01-01", None)];
            }),
            (
                Modernization,
                ERROR,
                "keine Erhöhung nach Modernisierung vorgesehen.",
                |c| {
                    c.history.terms = vec![term("index", "2022-01-01", None)];
                },
            ),
            (Modernization, ERROR, "schon ausgeschöpft.", |c| {
                c.history.amounts[1].reason = "modernization".into();
                c.history.amounts[1].base = 95_000;
                c.history.amounts[2].base = 95_000;
            }),
        ];
        for (kind, is_error, message, change) in cases {
            let mut contract = sample::contract();
            change(&mut contract);
            let mut input = sample::input(*kind);
            if !contract.comparables.is_empty() {
                input.begruendung = "wohnungen".into();
                input.wohnungen = format!("{}\nWeg 2\nWeg 3", contract.comparables[0].line);
            }
            let outcome = evaluate(*kind, &input, &contract, &sample::sender());
            let list = if *is_error {
                &outcome.errors
            } else {
                &outcome.warnings
            };
            assert!(
                list.iter().any(|text| text.contains(message)),
                "{kind:?}: „{message}“ fehlt in {:?} {:?}",
                outcome.errors,
                outcome.warnings
            );
            assert_eq!(
                outcome.draft.is_none(),
                *is_error,
                "{message}: {:?}",
                outcome.errors
            );
        }
    }

    #[test]
    fn takes_over_the_last_letter() {
        let contract = sample::contract();
        // Index: nach einer Vereinbarung deren Ausgangswert, nach einer Anpassung der neue Wert
        let agreement = sample::input(Kind::IndexAgreement);
        let next = Input::prefill(
            Kind::Index,
            &contract,
            Some(&agreement),
            Some((Kind::IndexAgreement, &agreement)),
        );
        assert_eq!(
            (next.index_alt.as_str(), next.index_alt_monat.as_str()),
            ("121,4", "2026-11")
        );
        let last = sample::input(Kind::Index);
        let next = Input::prefill(
            Kind::Index,
            &contract,
            Some(&last),
            Some((Kind::Index, &last)),
        );
        assert_eq!(
            (next.index_alt.as_str(), next.index_alt_monat.as_str()),
            ("123,6", "2026-11")
        );
        // Vergleichsmiete: die Begründung bleibt, Beträge und Datum gelten neu
        let mut last = sample::input(Kind::Comparable);
        last.datum = "2023-01-02".into();
        last.zusatz = "Nur damals".into();
        let next = Input::prefill(
            Kind::Comparable,
            &contract,
            Some(&last),
            Some((Kind::Comparable, &last)),
        );
        assert_eq!(next.mietspiegel, last.mietspiegel);
        assert_eq!(next.datum, contract.today.iso());
        assert!(next.neue_kaltmiete.is_empty() && next.zusatz.is_empty());
    }

    #[test]
    fn terms_block_other_kinds() {
        let mut contract = sample::contract();
        contract.history.terms = vec![legal::Term {
            kind: "index".into(),
            from: Date::parse("2022-01-01").unwrap(),
            until: None,
        }];
        let input = sample::input(Kind::Comparable);
        let outcome = evaluate(Kind::Comparable, &input, &contract, &sample::sender());
        assert!(
            outcome
                .errors
                .iter()
                .any(|e| e.contains("Indexmiete vereinbart")),
            "{:?}",
            outcome.errors
        );
        let input = sample::input(Kind::Index);
        let outcome = evaluate(Kind::Index, &input, &contract, &sample::sender());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    }

    #[test]
    fn carries_parts_of_components() {
        let mut contract = sample::contract();
        contract.history.amounts[2].parts = vec![legal::Part {
            id: Some(7),
            name: "Stellplatz 3".into(),
            rent: 4_000,
        }];
        let split = |amount: &NewAmount| -> Vec<(Option<i32>, i64)> {
            amount
                .parts
                .iter()
                .map(|part| (part.id, part.rent))
                .collect()
        };
        let input = Input::prefill(Kind::Comparable, &contract, None, None);
        assert_eq!(
            (input.zuschlag.as_str(), input.zuschlag_text.as_str()),
            ("40,00", "Stellplatz 3")
        );
        let mut input = sample::input(Kind::Index);
        input.ab = String::new();
        input.zusammensetzung.clear();
        input.fill_composition(Kind::Index, &contract);
        let draft = evaluate(Kind::Index, &input, &contract, &sample::sender())
            .draft
            .unwrap();
        // 680 → 715,91: Stellplatz 40 → 42,11
        let entries = draft.entries(Kind::Index, &input, &contract.history);
        assert_eq!(split(&entries.amounts[0]), [(Some(7), 4_211)]);
        let draft = run(Kind::Comparable, |_| {}).draft.unwrap();
        let entries = draft.entries(
            Kind::Comparable,
            &sample::input(Kind::Comparable),
            &contract.history,
        );
        assert_eq!(split(&entries.amounts[0]), [(Some(7), 4_000)]);
    }

    fn component(name: &str, amount: &str, art: &str, part: &str) -> Component {
        Component {
            bezeichnung: name.into(),
            betrag: amount.into(),
            art: art.into(),
            teil: part.into(),
        }
    }

    /// Summe einer Spalte in miete.teile oder miete.nebenkosten
    fn total(rows: &Value, column: &str) -> i64 {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| row[column].as_i64().unwrap())
            .sum()
    }

    #[test]
    fn composition_starts_with_current_rent() {
        let mut contract = sample::contract();
        contract.history.amounts[2].parts = vec![Part {
            id: Some(7),
            name: "Stellplatz 3".into(),
            rent: 4_000,
        }];
        for kind in [
            Kind::Index,
            Kind::IndexAgreement,
            Kind::GraduatedAgreement,
            Kind::Graduated,
        ] {
            let input = Input::prefill(kind, &contract, None, None);
            assert_eq!(input.zusammensetzung, "ja");
            assert_eq!(input.grundmiete, "640,00", "{kind:?}");
            assert_eq!(input.vorauszahlung, "200,00");
            assert_eq!(
                input.komponenten,
                [component("Stellplatz 3", "40,00", "kalt", "7")]
            );
        }
        assert!(
            Input::prefill(Kind::Comparable, &contract, None, None)
                .komponenten
                .is_empty()
        );
        // Unverändert hinterlegt eine Indexvereinbarung nur die Vertragsart
        let mut input = Input::prefill(Kind::IndexAgreement, &contract, None, None);
        input.index_alt = "121,4".into();
        input.index_alt_monat = "2026-11".into();
        let outcome = evaluate(Kind::IndexAgreement, &input, &contract, &sample::sender());
        let draft = outcome.draft.unwrap();
        assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
        assert!(
            draft
                .entries(Kind::IndexAgreement, &input, &contract.history)
                .amounts
                .is_empty()
        );
    }

    #[test]
    fn index_agreement_with_new_components() {
        let contract = sample::contract();
        let mut input = sample::input(Kind::IndexAgreement);
        input.grundmiete = "680".into();
        input.vorauszahlung = "190".into();
        input.komponenten = vec![
            component("Stellplatz 3", "40", "kalt", "7"),
            component("Küche", "30", "kalt", ""),
            component("Kabel", "15", "pauschale", ""),
        ];
        let outcome = evaluate(Kind::IndexAgreement, &input, &contract, &sample::sender());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert!(outcome.warnings.iter().any(|w| w.contains("„Küche“")));
        let draft = outcome.draft.unwrap();
        assert_eq!((draft.old_base, draft.new_base), (68_000, 75_000));
        assert_eq!((draft.prepayment, draft.prepayment_changed), (20_500, true));
        let rent = &draft.context["miete"];
        assert_eq!(rent["gesamt_neu"], 95_500);
        assert_eq!(
            (&rent["alt"], &rent["bisher"]),
            (&json!(75_000), &json!(68_000))
        );
        assert_eq!(total(&rent["teile"], "alt"), 68_000);
        assert_eq!(total(&rent["teile"], "neu"), 75_000);
        assert_eq!(total(&rent["nebenkosten"], "neu"), 20_500);
        assert_eq!(rent["nebenkosten"][1]["name"], "Kabel (Pauschale)");
        // Neue Miete: ein Jahr ab Beginn unverändert
        assert_eq!(draft.context["index"]["erste_anpassung"], "2028-02-01");
        let entries = draft.entries(Kind::IndexAgreement, &input, &contract.history);
        let amount = &entries.amounts[0];
        assert_eq!((amount.base, amount.prepayment), (75_000, 20_500));
        assert!(amount.replace_prepayment && amount.replace_parts);
        assert_eq!(amount.parts.len(), 2);
        // Doppelt gewählte Komponente der Einheit
        input.komponenten.push(component("Platz", "5", "kalt", "7"));
        let outcome = evaluate(Kind::IndexAgreement, &input, &contract, &sample::sender());
        assert!(
            outcome.errors[0].contains("zweimal"),
            "{:?}",
            outcome.errors
        );
    }

    #[test]
    fn graduated_agreement_with_components() {
        let contract = sample::contract();
        let mut input = sample::input(Kind::GraduatedAgreement);
        input.grundmiete = "620".into();
        input.komponenten = vec![
            component("Küche", "20", "kalt", ""),
            component("Stellplatz 3", "40", "kalt", "7"),
        ];
        let draft = evaluate(
            Kind::GraduatedAgreement,
            &input,
            &contract,
            &sample::sender(),
        )
        .draft
        .unwrap();
        // Dieselbe Miete, genauer aufgeteilt: Die Teile standen schon bisher darin
        let rent = &draft.context["miete"];
        assert_eq!(rent["teile"][1]["alt"], 2_000);
        assert_eq!(total(&rent["teile"], "alt"), 68_000);
        let stages = &draft.context["staffel"]["stufen"];
        assert_eq!(stages[2]["teile"], json!([68_500, 2_000, 4_000]));
        let entries = draft.entries(Kind::GraduatedAgreement, &input, &contract.history);
        assert_eq!(entries.amounts.len(), 3);
        assert!(entries.amounts.iter().all(|amount| amount.parts.len() == 2));

        // Beginn vor der ersten Stufe mit neuer Miete: eine eigene Zeile
        input.ab = "2027-01".into();
        input.grundmiete = "640".into();
        input.stufen = steps::from_lines("2028-01 720");
        let run = |input: &Input| {
            evaluate(
                Kind::GraduatedAgreement,
                input,
                &contract,
                &sample::sender(),
            )
        };
        let outcome = run(&input);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(draft.new_base, 70_000);
        assert_eq!(draft.context["staffel"]["stufen"][0]["kaltmiete"], 70_000);
        let entries = draft.entries(Kind::GraduatedAgreement, &input, &contract.history);
        let amounts: Vec<(String, i64)> = entries
            .amounts
            .iter()
            .map(|amount| (amount.from.iso_month(), amount.base))
            .collect();
        assert_eq!(
            amounts,
            [("2027-01".into(), 70_000), ("2028-01".into(), 72_000)]
        );
        // Danach muss die Miete ein Jahr gelten, die Komponenten müssen in jede Stufe passen
        input.stufen = steps::from_lines("2027-06 50\n2028-06 720");
        let errors = run(&input).errors.join("\n");
        assert!(errors.contains("weniger als ein Jahr"), "{errors}");
        assert!(errors.contains("Stufe ab 06/2027"), "{errors}");
    }

    #[test]
    fn index_scales_all_components() {
        let contract = sample::contract();
        let mut input = sample::input(Kind::Index);
        input.komponenten = vec![
            component("Stellplatz 3", "40", "kalt", "7"),
            component("Küche", "20", "kalt", ""),
            component("Kabel", "10", "pauschale", ""),
        ];
        let draft = evaluate(Kind::Index, &input, &contract, &sample::sender())
            .draft
            .unwrap();
        let rent = &draft.context["miete"];
        // 680 → 715,91
        assert_eq!(total(&rent["teile"], "alt"), 68_000);
        assert_eq!(total(&rent["teile"], "neu"), 71_591);
        assert_eq!(
            rent["teile"][2],
            json!({ "name": "Küche", "alt": 2_000, "neu": 2_106 })
        );
        assert_eq!(total(&rent["nebenkosten"], "neu"), 20_000);
        let entries = draft.entries(Kind::Index, &input, &contract.history);
        assert_eq!(entries.amounts[0].parts[1].rent, 2_106);
        assert_eq!(entries.amounts[0].charges[0].amount, 1_000);
        assert!(!entries.amounts[0].replace_prepayment);
        // Mehr als die Miete hergibt
        input.komponenten[1].betrag = "700".into();
        input.komponenten[2].betrag = "300".into();
        let errors = evaluate(Kind::Index, &input, &contract, &sample::sender())
            .errors
            .join("\n");
        assert!(
            errors.contains("mehr als die Nettokaltmiete von 680"),
            "{errors}"
        );
        assert!(errors.contains("Teile der Vorauszahlung"), "{errors}");
    }

    #[test]
    fn old_letters_load_and_rebuild() {
        // Gespeichert bis 0.22: Stufen als Text, keine Zusammensetzung
        let mut contract = sample::contract();
        contract.history.amounts[2].parts = vec![Part {
            id: Some(7),
            name: "Stellplatz 3".into(),
            rent: 4_000,
        }];
        let mut saved = serde_json::to_value(sample::input(Kind::GraduatedAgreement)).unwrap();
        let map = saved.as_object_mut().unwrap();
        for key in [
            "stufen",
            "zusammensetzung",
            "grundmiete",
            "vorauszahlung",
            "komponenten",
            "vorauszahlung_neu",
        ] {
            map.remove(key);
        }
        map.insert("staffeln".into(), json!("2027-03 700,00\n03/2028: 720 €"));
        let input = Input::from_json(saved);
        assert_eq!(input.stufen[1], Step::new("2028-03", "720 €"));
        assert!(input.staffeln.is_empty() && input.zusammensetzung.is_empty());
        let draft = evaluate(
            Kind::GraduatedAgreement,
            &input,
            &contract,
            &sample::sender(),
        )
        .draft
        .unwrap();
        assert_eq!(
            draft.context["staffel"]["stufen"][1]["teile"],
            json!([68_000, 4_000])
        );
        let entries = draft.entries(Kind::GraduatedAgreement, &input, &contract.history);
        assert_eq!(entries.amounts.len(), 2);
        assert_eq!(entries.amounts[0].parts[0].rent, 4_000);
        assert!(!entries.amounts[0].replace_parts && !entries.amounts[0].replace_prepayment);
    }

    #[test]
    fn free_letter_for_every_contract() {
        for term in ["standard", "graduated", "index"] {
            assert!(Kind::Free.allowed(term));
            assert!(
                Kind::choices(term)
                    .iter()
                    .any(|(slug, _, allowed)| *slug == "frei" && *allowed)
            );
        }
        assert!(!Kind::Free.records() && !Kind::Free.has_rent());
        let input = sample::input(Kind::Free);
        assert!(input.hinterlegen.is_empty());
        assert_eq!(input.gruss, "Mit freundlichen Grüßen");

        // Ohne Sollmieten, ohne Mietsache und mit eigener Grußformel
        let mut contract = sample::contract();
        contract.history.amounts.clear();
        let mut input = sample::input(Kind::Free);
        input.mietsache = String::new();
        input.gruss = "Viele Grüße".into();
        let outcome = evaluate(Kind::Free, &input, &contract, &sample::sender());
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let draft = outcome.draft.unwrap();
        assert_eq!(
            (draft.old_base, draft.new_base, draft.prepayment),
            (0, 0, 0)
        );
        assert_eq!(draft.effective, Date::parse("2026-12-01").unwrap());
        assert_eq!(draft.context["gruss"], "Viele Grüße");
        assert_eq!(draft.context["ort"], "Beispielstadt");
        assert!(
            draft
                .entries(Kind::Free, &input, &contract.history)
                .amounts
                .is_empty()
        );

        // Englisch: der allgemeine Gruß folgt der Sprache, Ort von Hand
        let outcome = run(Kind::Free, |input| {
            input.sprache = "en".into();
            input.ort = "Hamburg".into();
        });
        let context = outcome.draft.unwrap().context;
        assert_eq!(context["gruss"], "Yours sincerely");
        assert_eq!(context["ort"], "Hamburg");

        // Ein freies Schreiben ohne Mietsache leert sie im nächsten Schreiben nicht
        let free = Input {
            mietsache: String::new(),
            anrede: "Liebe Erika, lieber Max,".into(),
            ..sample::input(Kind::Free)
        };
        let next = Input::prefill(Kind::Comparable, &sample::contract(), Some(&free), None);
        assert_eq!(next.anrede, "Liebe Erika, lieber Max,");
        assert!(!next.mietsache.is_empty());

        let outcome = run(Kind::Free, |input| {
            input.betreff = " ".into();
            input.freitext = String::new();
        });
        assert!(outcome.draft.is_none());
        assert_eq!(
            outcome.errors,
            ["Betreff fehlt.", "Text des Schreibens fehlt."]
        );
    }

    #[test]
    fn builtin_templates_render() {
        let templates =
            common::tex::Templates::new("/nicht/vorhanden".into(), &crate::tex::TEMPLATES);
        for (language, closing, many) in [
            ("de", "Mit freundlichen", false),
            ("en", "Yours sincerely", false),
            ("de", "Mit freundlichen", true),
            ("en", "Yours sincerely", true),
        ] {
            for kind in Kind::ALL {
                let draft = run(kind, |input| {
                    input.sprache = language.into();
                    if many && kind.has_composition() {
                        input.komponenten = vec![
                            component("Stellplatz 3", "40", "kalt", "7"),
                            component("Küche & Möbel", "20", "kalt", ""),
                            component("Garten", "10", "kalt", ""),
                            component("Kabel", "15", "pauschale", ""),
                        ];
                    }
                })
                .draft
                .unwrap();
                let template = kind.template_in(language);
                let tex = templates
                    .render(&template, &draft.context, None)
                    .unwrap_or_else(|error| panic!("{template}: {error}"));
                assert!(tex.contains(r"\begin{letter}"));
                assert!(tex.contains(r"Erika \& Max Mustermann"));
                assert!(tex.contains(closing), "{template}");
                // Für einen Probelauf mit latex-builder
                if let Ok(dir) = std::env::var("TEX_OUT") {
                    std::fs::write(format!("{dir}/{many}_{template}"), &tex).unwrap();
                }
                if many && kind.has_composition() {
                    assert!(tex.contains(r"Küche \& Möbel"), "{template}: {tex}");
                    assert!(tex.contains("Kabel ("), "{template}: {tex}");
                }
                if kind == Kind::Free {
                    assert!(tex.contains(r"\item{} den Zugang zum Keller"), "{tex}");
                    assert!(tex.contains(r"Muster \& Söhne"), "{tex}");
                }
            }
        }
    }

    #[test]
    fn modernization_letters_explain_the_procedure() {
        let templates =
            common::tex::Templates::new("/nicht/vorhanden".into(), &crate::tex::TEMPLATES);
        let letters = |language: &str| -> Vec<String> {
            sample::inputs(Kind::Modernization)
                .into_iter()
                .enumerate()
                .map(|(index, mut input)| {
                    input.sprache = language.into();
                    let contract = sample::contract();
                    let outcome =
                        evaluate(Kind::Modernization, &input, &contract, &sample::sender());
                    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
                    let template = Kind::Modernization.template_in(language);
                    let context = outcome.draft.unwrap().context;
                    let tex = templates
                        .render(&template, &context, None)
                        .unwrap_or_else(|error| panic!("{template}: {error}"));
                    assert_eq!(missing_explanation(&template, &context, &tex), None);
                    if let Ok(dir) = std::env::var("TEX_OUT") {
                        std::fs::write(format!("{dir}/verfahren{index}_{template}"), &tex).unwrap();
                    }
                    tex
                })
                .collect()
        };
        let german = letters("de");
        assert!(!german[0].contains("559c") && !german[0].contains("559e"));
        for index in [1, 3] {
            assert!(german[index].contains("vereinfachten Verfahren"), "{index}");
            assert!(german[index].contains(r"30~\%"), "{index}");
        }
        for index in [2, 3] {
            assert!(german[index].contains(r"davon 10~\% im Jahr"), "{index}");
        }
        assert!(german[2].contains(r"15~\%"));
        assert!(german[4].contains(r"davon 8~\% im Jahr"));
        let english = letters("en");
        for index in [1, 3] {
            assert!(english[index].contains("simplified procedure"), "{index}");
        }
        assert!(english[2].contains(r"10~\% per year"));
    }
}
