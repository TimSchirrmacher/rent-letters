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
}

#[derive(Clone, Debug)]
pub struct History {
    pub start: Date,
    pub end: Option<Date>,
    /// Nach Monat aufsteigend
    pub amounts: Vec<Amount>,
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

    pub fn has_reason(&self, reason: &str) -> bool {
        self.amounts.iter().any(|amount| amount.reason == reason)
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
fn div_round(value: i64, divisor: i64) -> i64 {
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
        let amount = |from: &str, base: i64, prepayment: i64, reason: &str| Amount {
            from: d(from),
            base,
            prepayment,
            reason: reason.into(),
        };
        History {
            start: d("2023-04-01"),
            end: None,
            amounts: vec![
                amount("2023-04-01", 70_000, 20_000, "contract"),
                amount("2024-05-01", 70_000, 22_000, "prepayment"),
                amount("2025-02-01", 74_000, 22_000, "index"),
                amount("2025-09-01", 79_000, 22_000, "modernization"),
            ],
        }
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
