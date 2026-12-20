//! Fristen und Grenzen des BGB für Mietanpassungen. Beträge in Cent, Indexwerte, Prozente und
//! Flächen in Hundertsteln.

use crate::date::Date;

/// Sollmiete ab einem Monat, aus der Eingangskontrolle
#[derive(Clone, Debug)]
pub struct Amount {
    pub from: Date,
    pub base: i64,
    pub prepayment: i64,
    /// Anlass wie in rent_check.amounts: contract, graduated, index, comparable, modernization, …
    pub reason: String,
    /// Teile der Kaltmiete für Komponenten der Einheit (Stellplatz, Küche, …), der Rest gehört
    /// zur Wohnung selbst
    pub parts: Vec<Part>,
    /// Teile der Vorauszahlung, soweit beim Hinterlegen angegeben (rent_letters.compositions)
    pub charges: Vec<Charge>,
    /// Indexmiete: Monat des Verbraucherpreisindex, auf dem die Kaltmiete beruht
    pub index_month: Option<Date>,
}

impl Amount {
    /// Summe der Komponenten
    pub fn parts_total(&self) -> i64 {
        self.parts.iter().map(|part| part.rent).sum()
    }
}

/// Teil der Kaltmiete für eine Komponente
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Komponente der Einheit (properties.unit_parts), `None`: frei benannt
    pub id: Option<i32>,
    /// z. B. „Stellplatz 3“
    pub name: String,
    pub rent: i64,
}

impl Part {
    /// Dieselbe Komponente: gleiche ID, ohne ID gleicher Name
    pub fn is_same(&self, other: &Self) -> bool {
        match (self.id, other.id) {
            (Some(a), Some(b)) => a == b,
            _ => self.name.to_lowercase() == other.name.to_lowercase(),
        }
    }
}

/// Teil der Vorauszahlung: weitere Vorauszahlung oder Pauschale
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Charge {
    pub name: String,
    /// "vorauszahlung" oder "pauschale"
    pub art: String,
    pub amount: i64,
}

impl Charge {
    /// Name mit Art, wenn er sie nicht schon nennt: „Kabel (Pauschale)“
    pub fn label(&self, language: &str) -> String {
        let lower = self.name.to_lowercase();
        let (known, text) = match (self.art == "pauschale", language == "en") {
            (true, false) => (lower.contains("pauschal"), "Pauschale"),
            (true, true) => (
                lower.contains("pauschal") || lower.contains("flat"),
                "flat rate",
            ),
            (false, false) => (lower.contains("vorauszahl"), "Vorauszahlung"),
            (false, true) => (
                lower.contains("vorauszahl") || lower.contains("advance"),
                "advance payment",
            ),
        };
        if known {
            self.name.clone()
        } else {
            format!("{} ({text})", self.name)
        }
    }
}

/// Vertragsart ab einem Monat (rent_check.terms). Ohne Eintrag gilt standard.
#[derive(Clone, Debug)]
pub struct Term {
    /// standard: keine besondere Vereinbarung, graduated: Staffelmiete, index: Indexmiete
    pub kind: String,
    pub from: Date,
    /// Letzter Monat, danach gilt standard. Bei einer Staffelmiete ohne Angabe endet sie mit
    /// der letzten Stufe.
    pub until: Option<Date>,
}

#[derive(Clone, Debug)]
pub struct History {
    pub start: Date,
    pub end: Option<Date>,
    /// Nach Monat aufsteigend
    pub amounts: Vec<Amount>,
    /// Nach Monat aufsteigend
    pub terms: Vec<Term>,
}

impl History {
    /// Sollmiete im Monat
    pub fn at(&self, month: Date) -> Option<&Amount> {
        self.amounts
            .iter()
            .rev()
            .find(|amount| amount.from <= month)
    }

    /// Sollmiete im Monat vor `month`
    pub fn before(&self, month: Date) -> Option<&Amount> {
        self.amounts.iter().rev().find(|amount| amount.from < month)
    }

    /// Seit wann die Kaltmiete vor `month` unverändert ist: Monat der letzten Änderung, sonst
    /// Beginn des Mietverhältnisses. Erhöhungen nach Modernisierung (§ 559 BGB) zählen für die
    /// Sperrfristen nicht, Änderungen nur der Vorauszahlung (§ 560 BGB) ändern die Kaltmiete nicht.
    pub fn unchanged_since(&self, month: Date) -> Date {
        let mut since = self.start;
        let mut previous = None;
        for amount in self.amounts.iter().filter(|amount| amount.from < month) {
            if previous.is_some_and(|base| base != amount.base) && amount.reason != "modernization"
            {
                since = amount.from;
            }
            previous = Some(amount.base);
        }
        since
    }

    /// Bezug einer Indexmiete: Indexmonat der letzten Sollmiete, bei der einer eingetragen ist,
    /// dazu der Monat dieser Sollmiete
    pub fn index_reference(&self) -> Option<(Date, Date)> {
        self.amounts
            .iter()
            .rev()
            .find_map(|amount| Some((amount.from, amount.index_month?)))
    }

    pub fn has_reason(&self, reason: &str) -> bool {
        self.amounts.iter().any(|amount| amount.reason == reason)
    }

    /// Vereinbarung, die im Monat gilt. None: keine besondere, also standard.
    pub fn term_at(&self, month: Date) -> Option<&Term> {
        self.terms
            .iter()
            .rev()
            .find(|term| term.from <= month)
            .filter(|term| {
                term.kind != "standard" && self.term_end(term).is_none_or(|end| month <= end)
            })
    }

    /// Letzter Monat einer Vereinbarung: wie angegeben, bei einer Staffelmiete ohne Angabe die
    /// letzte hinterlegte Stufe. None: unbefristet.
    pub fn term_end(&self, term: &Term) -> Option<Date> {
        term.until.or_else(|| {
            (term.kind == "graduated")
                .then(|| {
                    self.amounts
                        .iter()
                        .rev()
                        .find(|amount| amount.from >= term.from && amount.reason == "graduated")
                        .map(|amount| amount.from)
                })
                .flatten()
        })
    }

    /// Vertragsart im Monat: standard, graduated oder index. Ohne hinterlegte Vertragsart
    /// geschätzt aus den Anlässen der Sollmieten.
    pub fn kind_at(&self, month: Date) -> &str {
        if self.terms.is_empty() {
            return if self.has_reason("index") {
                "index"
            } else if self.has_reason("graduated") {
                "graduated"
            } else {
                "standard"
            };
        }
        self.term_at(month)
            .map_or("standard", |term| term.kind.as_str())
    }

    /// Erste hinterlegte Änderung der Kaltmiete nach `month`
    pub fn next_change(&self, month: Date) -> Option<&Amount> {
        let mut base = self.at(month).map(|amount| amount.base);
        for amount in self.amounts.iter().filter(|amount| amount.from > month) {
            if base.is_some_and(|base| base != amount.base) {
                return Some(amount);
            }
            base = Some(amount.base);
        }
        None
    }

    /// Nächste rechtliche Möglichkeit einer Mieterhöhung, wenn keine Änderung der Kaltmiete
    /// mehr vereinbart ist. None, wenn eine vereinbart ist oder das Mietverhältnis vorher
    /// endet.
    pub fn next_possible(&self, today: Date) -> Option<Possibility> {
        let month = today.first_of_month();
        if self.next_change(month).is_some() {
            return None;
        }
        // Ist schon eine andere Vereinbarung für später geschlossen, zählt sie
        let reference = self
            .terms
            .iter()
            .find(|term| term.from > month)
            .map_or(month, |term| term.from);
        let since = self.unchanged_since(month.add_months(1));
        let possibility = match self.kind_at(reference) {
            "index" => {
                // § 557b Abs. 2 und 3: ein Jahr unverändert, ab dem übernächsten Monat
                let earliest = since.add_months(12).max(reference);
                let send = earliest.add_months(-2);
                Possibility {
                    kind: "index",
                    since,
                    send,
                    effective: earliest.max(index_effective(today.max(send))),
                    note: String::new(),
                }
            }
            "graduated" => {
                // Während der Laufzeit ist § 558 ausgeschlossen (§ 557a Abs. 2)
                let after = self
                    .term_at(reference)
                    .and_then(|term| self.term_end(term))
                    .map(|end| end.add_months(1));
                self.comparable_from(today, since, after, "nach der Staffel")
            }
            _ => {
                // Nach einer beendeten Staffel- oder Indexmiete erst nach ihrem Ende
                let ended = self
                    .terms
                    .iter()
                    .rev()
                    .find(|term| term.from <= reference)
                    .filter(|term| term.kind != "standard");
                let after = ended
                    .and_then(|term| term.until)
                    .map(|end| end.add_months(1));
                let graduated = ended.map_or(self.has_reason("graduated"), |term| {
                    term.kind == "graduated"
                });
                let note = if graduated { "nach der Staffel" } else { "" };
                self.comparable_from(today, since, after, note)
            }
        };
        Some(possibility)
            .filter(|possibility| self.end.is_none_or(|end| possibility.effective <= end))
    }

    /// Erhöhung bis zur Vergleichsmiete (§ 558, § 558b Abs. 1): Verlangen frühestens ein Jahr
    /// nach der letzten Erhöhung, wirksam frühestens nach 15 Monaten und ab dem dritten Monat
    /// nach Zugang. `after`: frühester Monat nach dem Ende einer Staffel- oder Indexmiete.
    fn comparable_from(
        &self,
        today: Date,
        since: Date,
        after: Option<Date>,
        note: &str,
    ) -> Possibility {
        let mut send = since.add_months(12);
        if let Some(after) = after {
            send = send.max(after);
        }
        let mut effective = since
            .add_months(15)
            .max(comparable_effective(today.max(send)));
        if let Some(after) = after {
            effective = effective.max(after);
        }
        Possibility {
            kind: "comparable",
            since,
            send,
            effective,
            note: note.to_owned(),
        }
    }
}

/// Frühester Termin einer Mieterhöhung
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Possibility {
    /// index: Anpassung der Indexmiete, comparable: Erhöhung bis zur Vergleichsmiete
    pub kind: &'static str,
    /// Kaltmiete unverändert seit
    pub since: Date,
    /// Zugang des Schreibens frühestens am
    pub send: Date,
    /// Neue Miete frühestens ab, bei Zugang im frühesten Monat oder in diesem Monat
    pub effective: Date,
    /// Zusatz, z. B. „nach der Staffel“
    pub note: String,
}

impl Possibility {
    /// „Vergleichsmiete: Verlangen ab 01.03.2027, wirksam ab 06/2027“ oder „… jetzt, bei Zugang
    /// bis 31.12.2026 wirksam ab 03/2027“
    pub fn describe(&self, today: Date) -> String {
        let (label, letter) = if self.kind == "index" {
            ("Indexanpassung", "Erklärung")
        } else {
            ("Vergleichsmiete", "Verlangen")
        };
        let note = if self.note.is_empty() {
            String::new()
        } else {
            format!(" {}", self.note)
        };
        if self.send <= today {
            format!(
                "{label}{note}: {letter} jetzt möglich, bei Zugang bis {} wirksam ab {}",
                today.last_of_month(),
                self.effective.short_month()
            )
        } else {
            format!(
                "{label}{note}: {letter} ab {}, wirksam ab {}",
                self.send,
                self.effective.short_month()
            )
        }
    }
}

/// Indexmiete: zu zahlen ab Beginn des übernächsten Monats nach Zugang der Erklärung
/// (§ 557b Abs. 3 Satz 3 BGB)
pub fn index_effective(receipt: Date) -> Date {
    receipt.first_of_month().add_months(2)
}

/// Vergleichsmiete: geschuldet ab Beginn des dritten Kalendermonats nach Zugang des Verlangens
/// (§ 558b Abs. 1 BGB)
pub fn comparable_effective(receipt: Date) -> Date {
    receipt.first_of_month().add_months(3)
}

/// Modernisierung: geschuldet ab Beginn des dritten Monats nach Zugang der Erklärung, sechs
/// Monate später ohne ordnungsgemäße Ankündigung (§ 559b Abs. 2 BGB)
pub fn modernization_effective(receipt: Date, delayed: bool) -> Date {
    receipt
        .first_of_month()
        .add_months(if delayed { 9 } else { 3 })
}

/// Zustimmungsfrist: bis zum Ablauf des zweiten Kalendermonats nach Zugang (§ 558b Abs. 2 BGB)
pub fn consent_deadline(receipt: Date) -> Date {
    receipt.first_of_month().add_months(2).last_of_month()
}

/// Miete nach Indexänderung, auf Cent gerundet
pub fn indexed(rent: i64, old_index: i64, new_index: i64) -> i64 {
    div_round(rent * new_index, old_index)
}

/// Änderung des Index in Hundertstel Prozent, gerundet
pub fn percent_change(old_index: i64, new_index: i64) -> i64 {
    div_round((new_index - old_index) * 10_000, old_index)
}

/// Höchste Miete nach der Kappungsgrenze (§ 558 Abs. 3 BGB), abgerundet auf Cent
pub fn cap_limit(base: i64, percent: i64) -> i64 {
    base * (100 + percent) / 100
}

/// Miete für eine Fläche aus Cent je m² und Hundertstel m², abgerundet auf Cent
pub fn for_area(per_square_metre: i64, area: i64) -> i64 {
    per_square_metre * area / 100
}

/// Cent je m², gerundet
pub fn per_square_metre(rent: i64, area: i64) -> i64 {
    div_round(rent * 100, area)
}

/// Ganzzahlige Division, kaufmännisch gerundet. `divisor` ist positiv.
pub fn div_round(value: i64, divisor: i64) -> i64 {
    if value >= 0 {
        (2 * value + divisor) / (2 * divisor)
    } else {
        -((-2 * value + divisor) / (2 * divisor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    fn history() -> History {
        History {
            start: d("2023-04-01"),
            end: None,
            amounts: vec![
                amount("2023-04-01", 70_000, 20_000, "contract"),
                amount("2024-05-01", 70_000, 22_000, "prepayment"),
                amount("2025-02-01", 74_000, 22_000, "index"),
                amount("2025-09-01", 79_000, 22_000, "modernization"),
            ],
            terms: Vec::new(),
        }
    }

    fn amount(from: &str, base: i64, prepayment: i64, reason: &str) -> Amount {
        Amount {
            from: d(from),
            base,
            prepayment,
            reason: reason.into(),
            parts: Vec::new(),
            charges: Vec::new(),
            index_month: None,
        }
    }

    fn term(kind: &str, from: &str, until: Option<&str>) -> Term {
        Term {
            kind: kind.into(),
            from: d(from),
            until: until.map(d),
        }
    }

    fn possible(history: &History) -> String {
        let today = d("2026-12-17");
        history
            .next_possible(today)
            .map(|possibility| possibility.describe(today))
            .unwrap_or_default()
    }

    #[test]
    fn deadlines() {
        assert_eq!(index_effective(d("2026-12-16")), d("2027-02-01"));
        assert_eq!(index_effective(d("2026-12-01")), d("2027-02-01"));
        assert_eq!(comparable_effective(d("2026-12-31")), d("2027-03-01"));
        assert_eq!(consent_deadline(d("2026-12-16")), d("2027-02-28"));
        assert_eq!(consent_deadline(d("2027-01-02")), d("2027-03-31"));
    }

    #[test]
    fn finds_unchanged_rent() {
        let history = history();
        // Vorauszahlung allein ändert nichts, Modernisierung zählt nicht
        assert_eq!(history.unchanged_since(d("2025-01-01")), d("2023-04-01"));
        assert_eq!(history.unchanged_since(d("2027-01-01")), d("2025-02-01"));
        assert_eq!(history.at(d("2025-08-01")).unwrap().base, 74_000);
        assert_eq!(history.before(d("2025-09-01")).unwrap().base, 74_000);
        assert!(history.at(d("2023-03-01")).is_none());
    }

    #[test]
    fn finds_next_possibility() {
        let mut history = History {
            start: d("2023-04-01"),
            end: None,
            amounts: vec![
                amount("2023-04-01", 70_000, 20_000, "contract"),
                amount("2025-02-01", 74_000, 20_000, "comparable"),
            ],
            terms: Vec::new(),
        };
        // Seit 02/2025 unverändert: Verlangen ab 01.02.2026 möglich, wirksam im dritten Monat
        assert_eq!(
            possible(&history),
            "Vergleichsmiete: Verlangen jetzt möglich, bei Zugang bis 31.12.2026 wirksam ab 03/2027"
        );
        history
            .amounts
            .push(amount("2026-06-01", 77_000, 20_000, "comparable"));
        assert_eq!(
            possible(&history),
            "Vergleichsmiete: Verlangen ab 01.06.2027, wirksam ab 09/2027"
        );
        // Vereinbarte Erhöhung: nichts zu bestimmen
        history
            .amounts
            .push(amount("2027-06-01", 80_000, 20_000, "comparable"));
        assert_eq!(possible(&history), "");
        history.amounts.pop();
        // Endet vorher
        history.end = Some(d("2027-08-01"));
        assert_eq!(possible(&history), "");
        history.end = None;

        // Indexmiete: ein Jahr unverändert, Erklärung zwei Monate vorher
        history.terms = vec![term("index", "2023-04-01", None)];
        history.amounts[2].from = d("2026-03-01");
        assert_eq!(
            possible(&history),
            "Indexanpassung: Erklärung ab 01.01.2027, wirksam ab 03/2027"
        );

        // Staffel bis zur letzten Stufe 01/2026, danach 15 Monate
        history.terms = vec![term("graduated", "2024-01-01", None)];
        history.amounts = vec![
            amount("2024-01-01", 70_000, 20_000, "graduated"),
            amount("2025-01-01", 72_000, 20_000, "graduated"),
            amount("2026-01-01", 74_000, 20_000, "graduated"),
        ];
        assert_eq!(
            possible(&history),
            "Vergleichsmiete nach der Staffel: Verlangen ab 01.01.2027, wirksam ab 04/2027"
        );
        // Staffel läuft bis 06/2027: Verlangen erst danach
        history.terms[0].until = Some(d("2027-06-01"));
        assert_eq!(
            possible(&history),
            "Vergleichsmiete nach der Staffel: Verlangen ab 01.07.2027, wirksam ab 10/2027"
        );
        assert_eq!(history.kind_at(d("2027-06-01")), "graduated");
        assert_eq!(history.kind_at(d("2027-07-01")), "standard");
        // Ab 2027-03 vereinbarte Indexmiete zählt schon jetzt
        history.terms = vec![term("index", "2027-03-01", None)];
        assert_eq!(
            possible(&history),
            "Indexanpassung: Erklärung ab 01.01.2027, wirksam ab 03/2027"
        );
    }

    #[test]
    fn calculates_rents() {
        // VPI 117,4 → 121,4: 750,00 € × 121,4 / 117,4 = 775,553… → 775,55 €
        assert_eq!(indexed(75_000, 11_740, 12_140), 77_555);
        assert_eq!(percent_change(11_740, 12_140), 341);
        assert_eq!(percent_change(12_140, 11_740), -329);
        assert_eq!(cap_limit(70_000, 20), 84_000);
        assert_eq!(cap_limit(65_555, 15), 75_388);
        // 9,80 €/m² × 72,5 m² = 710,50 €
        assert_eq!(for_area(980, 7_250), 71_050);
        assert_eq!(per_square_metre(75_000, 7_250), 1_034);
    }
}
