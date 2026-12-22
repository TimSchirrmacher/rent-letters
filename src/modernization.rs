//! Mieterhöhung nach Modernisierung: Kosten, Pauschalen und Grenzen der Verfahren.
//!
//! Stand der §§ 559 bis 559f BGB: 29.07.2026 (Gebäudemodernisierungsgesetz, GModG).
//!
//! - § 559: 8 % im Jahr, Erhaltungsanteil nach Angabe. Für den Einbau einer Heizung gilt auch
//!   hier die Grenze von 0,50 € je m² (Abs. 3a Satz 3).
//! - § 559c, vereinfachtes Verfahren: höchstens 10.000 € geltend gemachte Kosten je Wohnung,
//!   pauschal 30 % Erhaltung. „Mietrecht II“ (BT-Drs. 21/6807, vom Bundestag am 17.12.2026 in der
//!   Fassung 21/9936 beschlossen) hebt die Grenze ab dem Tag nach der Verkündung auf 20.000 € an,
//!   außer für vorher angekündigte Maßnahmen. Das Datum steht in `rent_letters.settings`.
//! - § 559e, Heizung mit Förderung: 10 % im Jahr, pauschal 15 % Erhaltung außer für Heizungen
//!   mit Gas, Heizöl oder Flüssiggas (§ 43 GModG), Drittmittel werden abgezogen. Über § 559e
//!   Abs. 4 geht auch dafür das vereinfachte Verfahren.
//! - § 559f, Wärmepumpe ohne Nachweis der Jahresarbeitszahl: nur die Hälfte der Kosten.

use crate::{
    date::Date,
    form::Input,
    format::parse_amount,
    legal::{self, History},
};

/// Höchste Kosten je Wohnung im vereinfachten Verfahren (§ 559c Abs. 1 Satz 1 BGB)
pub const SIMPLIFIED_LIMIT: i64 = 1_000_000;
/// Dasselbe nach Mietrecht II
pub const SIMPLIFIED_LIMIT_REFORM: i64 = 2_000_000;
/// Anrechnung früherer Kosten und Sperre danach (§ 559c Abs. 2 und 4 BGB)
const SIMPLIFIED_MONTHS: i32 = 60;
/// Grenze für Heizungen in Cent je m² (§ 559 Abs. 3a Satz 3, § 559e Abs. 3 BGB)
const HEATING_CAP: i64 = 50;
/// Zeitraum der Kappungsgrenzen (§ 559 Abs. 3a BGB)
const CAP_MONTHS: i32 = 72;

/// Einbau oder Aufstellung einer Heizung
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heating {
    /// Andere Maßnahme
    No,
    /// Mit Förderung, § 559e BGB
    Funded,
    /// Nach § 559 BGB, z. B. ohne Förderung
    Unfunded,
}

/// Verfahren und Angaben aus dem Formular
#[derive(Clone, Debug)]
pub struct Costs {
    pub heating: Heating,
    pub simplified: bool,
    /// Wärmepumpe ohne Nachweis der Jahresarbeitszahl (§ 559f Abs. 2 BGB)
    pub halved: bool,
    pub costs: i64,
    /// Eingetragener Erhaltungsanteil
    pub upkeep: i64,
    /// Davon für eine Heizung mit Gas, Heizöl oder Flüssiggas (§ 43 GModG)
    pub fossil: i64,
    pub funding: i64,
    pub area: Option<i64>,
    pub total_area: Option<i64>,
}

/// Rechenweg bis zur Erhöhung ohne Kappung
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calculation {
    /// Prozent der Kosten im Jahr
    pub rate: i64,
    /// Pauschale für Erhaltung in Prozent, 0: nach Angabe
    pub flat_rate: i64,
    /// Davon pauschaler Erhaltungsanteil
    pub flat_upkeep: i64,
    /// Erhaltungsanteil insgesamt
    pub upkeep: i64,
    /// Nach Abzug von Erhaltung und Drittmitteln
    pub remaining: i64,
    /// Umlagefähige Kosten, bei § 559f die Hälfte davon
    pub eligible: i64,
    /// Anteil der Wohnung daran
    pub share: i64,
    pub yearly: i64,
    pub monthly: i64,
}

fn parse(value: &str) -> Option<i64> {
    parse_amount(value, false).ok().flatten()
}

impl Costs {
    /// Liest die Angaben ohne Prüfung. None ohne Kosten.
    pub fn read(input: &Input) -> Option<Self> {
        let amount = |value: &str| parse(value).unwrap_or(0).max(0);
        let (heating, simplified) = (heating(input), simplified(input));
        let funded = heating == Heating::Funded && !simplified;
        let fossil = if funded { amount(&input.mod_fossil) } else { 0 };
        // Die Pauschalen ersetzen die Angabe, außer für Heizungen nach § 43 GModG
        let flat = simplified || (funded && fossil == 0);
        Some(Self {
            heating,
            simplified,
            halved: heating != Heating::No && input.mod_wp_ohne_nachweis == "ja",
            costs: parse(&input.mod_kosten)?,
            upkeep: if flat {
                0
            } else {
                amount(&input.mod_instandhaltung)
            },
            fossil,
            funding: amount(&input.mod_drittmittel),
            area: parse(&input.flaeche),
            total_area: parse(&input.mod_flaeche_gesamt).filter(|total| *total > 0),
        })
    }

    /// Wie bisher: § 559 BGB ohne Besonderheiten
    pub fn is_plain(&self) -> bool {
        self.heating == Heating::No && !self.simplified
    }

    /// Anteil der Wohnung, nach Wohnfläche. None ohne Fläche.
    fn share_of(&self, amount: i64) -> Option<i64> {
        match self.total_area {
            None => Some(amount),
            Some(total) => {
                i64::try_from(i128::from(amount) * i128::from(self.area?) / i128::from(total)).ok()
            }
        }
    }

    /// Grundlage der Pauschale und Teil der Kosten, der für das vereinfachte Verfahren zählt.
    /// Nach § 559 gehören Drittmittel nicht zu den aufgewendeten Kosten (§ 559a Abs. 1), nach
    /// § 559e Abs. 1 werden sie erst von den aufgewendeten Kosten abgezogen.
    fn base(&self) -> i64 {
        if self.heating == Heating::Funded {
            self.costs
        } else {
            self.costs - self.funding
        }
    }

    /// Für die Wohnung geltend gemachte Kosten vor Abzug der Erhaltung (§ 559c Abs. 1 und 2)
    pub fn claimed(&self) -> Option<i64> {
        self.share_of(self.base()).map(|claimed| claimed.max(0))
    }

    pub fn calculate(&self) -> Option<Calculation> {
        let funded = self.heating == Heating::Funded;
        let rate = if funded { 10 } else { 8 };
        let flat_rate = match (self.simplified, funded) {
            (true, _) => 30,
            (false, true) => 15,
            (false, false) => 0,
        };
        let flat_upkeep = legal::div_round((self.base() - self.fossil).max(0) * flat_rate, 100);
        let upkeep = flat_upkeep + self.upkeep;
        let remaining = self.costs - upkeep - self.funding;
        let eligible = if self.halved {
            remaining / 2
        } else {
            remaining
        };
        let share = self.share_of(eligible)?;
        Some(Calculation {
            rate,
            flat_rate,
            flat_upkeep,
            upkeep,
            remaining,
            eligible,
            share,
            yearly: (share * rate + 50) / 100,
            monthly: (share * rate + 600) / 1200,
        })
    }
}

pub fn simplified(input: &Input) -> bool {
    input.mod_vereinfacht == "ja"
}

/// Kostengrenze des vereinfachten Verfahrens. Mietrecht II gilt seit `reform`, aber nicht für
/// Maßnahmen, die dem Mieter vorher angekündigt wurden (Übergangsvorschrift im EGBGB, Abs. 3).
/// None: Der Zugang der Ankündigung fehlt, und von ihm hängt die Grenze ab.
pub fn cost_limit(input: &Input, reform: Option<Date>, receipt: Date) -> Option<i64> {
    let Some(since) = reform.filter(|since| receipt >= *since) else {
        return Some(SIMPLIFIED_LIMIT);
    };
    if input.mod_angekuendigt == "ja" && Date::parse(&input.mod_angekuendigt_am)? < since {
        Some(SIMPLIFIED_LIMIT)
    } else {
        Some(SIMPLIFIED_LIMIT_REFORM)
    }
}

pub fn heating(input: &Input) -> Heating {
    match input.mod_heizung.as_str() {
        "foerderung" => Heating::Funded,
        "ohne" => Heating::Unfunded,
        _ => Heating::No,
    }
}

/// Gespeichertes Schreiben über eine Erhöhung nach Modernisierung
#[derive(Clone, Debug)]
pub struct Earlier {
    pub id: i32,
    pub date: Date,
    pub receipt: Date,
    pub effective: Date,
    /// Hinterlegt oder per Mail verschickt, sonst zählt es nicht
    pub sent: bool,
    pub simplified: bool,
    pub heating: bool,
    /// Für die Wohnung geltend gemachte Kosten vor Abzug der Erhaltung
    pub claimed: i64,
    pub increase: i64,
}

impl Earlier {
    pub fn new(
        id: i32,
        (date, effective): (Date, Date),
        sent: bool,
        increase: i64,
        input: &Input,
    ) -> Self {
        Self {
            id,
            date,
            receipt: Date::parse(&input.zugang).unwrap_or(date),
            effective,
            sent,
            simplified: simplified(input),
            heating: heating(input) != Heating::No,
            claimed: Costs::read(input)
                .and_then(|costs| costs.claimed())
                .unwrap_or(0),
            increase,
        }
    }

    /// Letzter Tag der Sperre nach einer Erhöhung im vereinfachten Verfahren (§ 559c Abs. 4)
    pub fn blocked_until(&self) -> Date {
        self.receipt.add_months(SIMPLIFIED_MONTHS)
    }

    /// In den fünf Jahren vor dem Zugang (§ 559c Abs. 2)
    pub fn is_recent(&self, receipt: Date) -> bool {
        self.effective >= receipt.add_months(-SIMPLIFIED_MONTHS)
    }
}

/// Monate der letzten fünf Jahre mit einer hinterlegten Modernisierungserhöhung, zu der es kein
/// Schreiben gibt: Kosten und Verfahren sind dann unbekannt
pub fn unknown_months(
    history: &History,
    letters: &[Earlier],
    receipt: Date,
    effective: Date,
) -> Vec<Date> {
    let since = receipt.add_months(-SIMPLIFIED_MONTHS);
    increases(history, effective)
        .filter(|(from, _)| *from >= since)
        .filter(|(from, _)| !letters.iter().any(|letter| letter.effective == *from))
        .map(|(from, _)| from)
        .collect()
}

/// Hinterlegte Erhöhungen nach Modernisierung vor einem Monat
fn increases(history: &History, before: Date) -> impl Iterator<Item = (Date, i64)> + '_ {
    history
        .amounts
        .windows(2)
        .filter(move |pair| pair[1].from < before && pair[1].reason == "modernization")
        .map(|pair| (pair[1].from, (pair[1].base - pair[0].base).max(0)))
        .filter(|(_, increase)| *increase > 0)
}

/// Kappungsgrenze in Cent je Monat
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cap {
    /// 3 € oder 2 € je m², für Heizungen 0,50 €
    pub per_square_metre: i64,
    pub total: i64,
    /// Davon durch frühere Erhöhungen in sechs Jahren verbraucht
    pub used: i64,
}

impl Cap {
    pub fn room(&self) -> i64 {
        (self.total - self.used).max(0)
    }
}

/// Grenzen für eine Erhöhung ab `effective`: die allgemeine (§ 559 Abs. 3a Satz 1 und 2 BGB) aus
/// allen hinterlegten Modernisierungserhöhungen und für eine Heizung zusätzlich 0,50 € je m²
/// (§ 559 Abs. 3a Satz 3, § 559e Abs. 3 BGB) aus den früheren Schreiben zu Heizungen.
/// `apartment` ist die Kaltmiete ohne Komponenten.
pub fn caps(
    history: &History,
    letters: &[Earlier],
    heating: bool,
    (apartment, area): (i64, i64),
    effective: Date,
) -> (Cap, Option<Cap>) {
    let window = effective.add_months(-CAP_MONTHS);
    let per_square_metre = if apartment * 100 / area.max(1) < 700 {
        200
    } else {
        300
    };
    let general = Cap {
        per_square_metre,
        total: per_square_metre * area / 100,
        used: increases(history, effective)
            .filter(|(from, _)| *from > window)
            .map(|(_, increase)| increase)
            .sum(),
    };
    let heating = heating.then(|| Cap {
        per_square_metre: HEATING_CAP,
        total: HEATING_CAP * area / 100,
        used: letters
            .iter()
            .filter(|letter| letter.heating && letter.effective > window)
            .map(|letter| letter.increase.max(0))
            .sum(),
    });
    (general, heating)
}

/// Die engere der beiden Grenzen
pub fn binding((general, heating): (Cap, Option<Cap>)) -> Cap {
    heating
        .filter(|heating| heating.room() <= general.room())
        .unwrap_or(general)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn costs(heating: Heating, simplified: bool) -> Costs {
        Costs {
            heating,
            simplified,
            halved: false,
            costs: 1_000_000,
            upkeep: 0,
            fossil: 0,
            funding: 0,
            area: Some(7_250),
            total_area: None,
        }
    }

    #[test]
    fn plain_procedure_unchanged() {
        // 60.000 − 12.000 − 6.000 = 42.000 €, davon 72,5 / 300 m² = 10.150 €, 8 % = 812 €
        let plain = Costs {
            costs: 6_000_000,
            upkeep: 1_200_000,
            funding: 600_000,
            total_area: Some(30_000),
            ..costs(Heating::No, false)
        };
        let result = plain.calculate().unwrap();
        assert_eq!((result.rate, result.flat_rate), (8, 0));
        assert_eq!(result.upkeep, 1_200_000);
        assert_eq!((result.eligible, result.share), (4_200_000, 1_015_000));
        assert_eq!((result.yearly, result.monthly), (81_200, 6_767));
        assert!(plain.is_plain());
    }

    #[test]
    fn simplified_procedure_deducts_thirty_percent() {
        // 10.000 € − 30 % = 7.000 €, 8 % = 560 € im Jahr = 46,67 € im Monat
        let result = costs(Heating::No, true).calculate().unwrap();
        assert_eq!((result.rate, result.flat_upkeep), (8, 300_000));
        assert_eq!((result.eligible, result.monthly), (700_000, 4_667));
        // Zuschüsse gehören nicht zu den geltend gemachten Kosten:
        // 12.000 − 2.000 = 10.000 €, − 30 % = 7.000 €
        let funded = Costs {
            costs: 1_200_000,
            funding: 200_000,
            ..costs(Heating::No, true)
        };
        assert_eq!(funded.claimed(), Some(SIMPLIFIED_LIMIT));
        assert_eq!(funded.calculate().unwrap().eligible, 700_000);
        // Die Grenze gilt je Wohnung: 40.000 € auf 290 m² = 10.000 € für 72,5 m²
        let house = Costs {
            costs: 4_000_000,
            total_area: Some(29_000),
            ..costs(Heating::No, true)
        };
        assert_eq!(house.claimed(), Some(1_000_000));
        assert_eq!(house.calculate().unwrap().share, 700_000);
    }

    #[test]
    fn heating_with_funding() {
        // 30.000 € − 15 % − 9.000 € Förderung = 16.500 €, 10 % = 1.650 € = 137,50 € im Monat
        let funded = Costs {
            costs: 3_000_000,
            funding: 900_000,
            ..costs(Heating::Funded, false)
        };
        let result = funded.calculate().unwrap();
        assert_eq!((result.rate, result.flat_upkeep), (10, 450_000));
        assert_eq!((result.yearly, result.monthly), (165_000, 13_750));
        // Wärmepumpe ohne Nachweis: die Hälfte, 8.250 € → 68,75 €
        let halved = Costs {
            halved: true,
            ..funded.clone()
        }
        .calculate()
        .unwrap();
        assert_eq!((halved.remaining, halved.eligible), (1_650_000, 825_000));
        assert_eq!(halved.monthly, 6_875);
        // 10.000 € für den Gaskessel: 15 % nur von 20.000 €, dazu 4.000 € nach Angabe
        let hybrid = Costs {
            fossil: 1_000_000,
            upkeep: 400_000,
            ..funded.clone()
        }
        .calculate()
        .unwrap();
        assert_eq!((hybrid.flat_upkeep, hybrid.upkeep), (300_000, 700_000));
        assert_eq!(hybrid.eligible, 1_400_000);
        // Vereinfacht über § 559e Abs. 4: 10.000 € − 30 % − 2.000 € = 5.000 €, 10 %
        let simplified = Costs {
            funding: 200_000,
            ..costs(Heating::Funded, true)
        };
        assert_eq!(simplified.claimed(), Some(1_000_000));
        let result = simplified.calculate().unwrap();
        assert_eq!((result.eligible, result.monthly), (500_000, 4_167));
        // Ohne Förderung § 559: 8 %, keine Pauschale
        let unfunded = costs(Heating::Unfunded, false).calculate().unwrap();
        assert_eq!((unfunded.rate, unfunded.flat_rate), (8, 0));
        assert_eq!(unfunded.monthly, 6_667);
    }

    #[test]
    fn narrower_cap_wins() {
        let cap = |per_square_metre, total, used| Cap {
            per_square_metre,
            total,
            used,
        };
        let general = cap(300, 21_750, 20_000);
        let heating = cap(50, 3_625, 0);
        assert_eq!(binding((general, None)), general);
        // Noch 17,50 € allgemein, 36,25 € für Heizungen
        assert_eq!(binding((general, Some(heating))), general);
        let free = cap(300, 21_750, 0);
        assert_eq!(binding((free, Some(heating))), heating);
        assert_eq!(cap(50, 3_625, 4_000).room(), 0);
    }
}
