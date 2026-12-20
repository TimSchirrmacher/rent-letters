//! Stufen einer Staffelmiete, beliebig viele: je ein Monat und die Miete ab dann. Im Formular
//! eine Zeile je Stufe, bedient wie die Komponenten (components.rs, `static/komponenten.js`).
//!
//! Gemeinsamer Code von rent-letters und lease-contracts, mit `templates/step_row.html`.

use serde::{Deserialize, Serialize};

use crate::{date::Date, format::parse_amount};

/// Präfix der Formularfelder: `staffel_monat`, `staffel_betrag`, je Zeile in dieser Reihenfolge
pub const FIELD: &str = "staffel_";

/// Wert von `aktion` für eine neue leere Zeile (ohne JavaScript)
pub const ADD: &str = "staffel-neu";

/// Präfix von `aktion` zum Entfernen der Zeile mit dem Index dahinter (ohne JavaScript)
pub const REMOVE: &str = "staffel-entfernen-";

/// Eine Stufe, als Text wie eingegeben
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Step {
    /// JJJJ-MM; was sich nicht lesen lässt, bleibt für die Fehlermeldung stehen
    pub monat: String,
    pub betrag: String,
}

impl Step {
    pub fn new(month: &str, amount: &str) -> Self {
        let month = month.trim();
        Self {
            monat: parse_month(month).map_or_else(|| month.to_owned(), Date::iso_month),
            betrag: amount.trim().to_owned(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.monat.is_empty() && self.betrag.is_empty()
    }
}

/// Monat, auch als Datum „01.03.2027“
fn parse_month(text: &str) -> Option<Date> {
    Date::parse_month(text).or_else(|| {
        let mut parts = text.split('.');
        let (_, month, year) = (parts.next()?, parts.next()?, parts.next()?);
        Date::new(year.parse().ok()?, month.parse().ok()?, 1)
    })
}

/// Liest die Zeilen aus den Formularfeldern und gibt die übrigen Felder zurück. Leere Zeilen
/// fallen weg, ebenso die Zeile, die `aktion` entfernt.
pub fn from_fields(fields: Vec<(String, String)>) -> (Vec<Step>, Vec<(String, String)>) {
    let (mut months, mut amounts, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    let mut removed = None;
    for (key, value) in fields {
        match key.strip_prefix(FIELD) {
            Some("monat") => months.push(value),
            Some("betrag") => amounts.push(value),
            _ => {
                if key == "aktion" {
                    removed = value
                        .strip_prefix(REMOVE)
                        .and_then(|index| index.parse::<usize>().ok());
                }
                rest.push((key, value));
            }
        }
    }
    let cell = |column: &[String], index: usize| column.get(index).cloned().unwrap_or_default();
    let steps = (0..months.len().max(amounts.len()))
        .filter(|index| Some(*index) != removed)
        .map(|index| Step::new(&cell(&months, index), &cell(&amounts, index)))
        .filter(|step| !step.is_empty())
        .collect();
    (steps, rest)
}

/// Aus dem früheren Textfeld mit einer Stufe je Zeile: „2027-03 850,00“, „03/2027: 850 €“ oder
/// „01.03.2027 850“
pub fn from_lines(text: &str) -> Vec<Step> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (month, amount) = line
                .split_once(|c: char| c.is_whitespace() || c == ':' || c == ';')
                .unwrap_or((line, ""));
            Step::new(month, amount.trim_start_matches([':', ';', ' ']))
        })
        .collect()
}

/// Monat und Miete in Cent je Stufe, sonst die Fehlermeldungen. Leere Zeilen zählen nicht.
pub fn parse(steps: &[Step]) -> Result<Vec<(Date, i64)>, Vec<String>> {
    let mut list = Vec::new();
    let mut errors = Vec::new();
    for (index, step) in steps.iter().filter(|step| !step.is_empty()).enumerate() {
        let month = Date::parse_month(&step.monat);
        let label = match month {
            Some(month) => format!("Stufe ab {}", month.short_month()),
            None => format!("Stufe {}", index + 1),
        };
        if month.is_none() {
            errors.push(if step.monat.is_empty() {
                format!("{label}: bitte den Monat angeben (MM/JJJJ).")
            } else {
                format!(
                    "{label}: „{}“ ist kein gültiger Monat (MM/JJJJ).",
                    step.monat
                )
            });
        }
        match parse_amount(&step.betrag, false) {
            Ok(Some(amount)) if amount > 0 => {
                if let Some(month) = month {
                    list.push((month, amount));
                }
            }
            Ok(Some(_)) => errors.push(format!("{label}: die Miete muss größer als 0 sein.")),
            Ok(None) => errors.push(format!("{label}: bitte die Miete angeben.")),
            Err(message) => errors.push(format!("{label}: {message}.")),
        }
    }
    if errors.is_empty() {
        Ok(list)
    } else {
        Err(errors)
    }
}

/// Eine Zeile im Formular
pub struct Row {
    pub step: Step,
    /// Wert von `aktion` zum Entfernen ohne JavaScript
    pub remove: String,
}

/// Die Zeilen des Formulars, mit `extra` einer leeren am Ende
pub fn rows(steps: &[Step], extra: bool) -> Vec<Row> {
    steps
        .iter()
        .cloned()
        .chain(extra.then(Step::default))
        .enumerate()
        .map(|(index, step)| Row {
            step,
            remove: format!("{REMOVE}{index}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rows_from_form() {
        let fields = |action: &str| {
            [
                ("ab", "03/2027"),
                ("staffel_monat", "03/2027"),
                ("staffel_betrag", "700"),
                ("staffel_monat", ""),
                ("staffel_betrag", " "),
                ("staffel_monat", "03/2028"),
                ("staffel_betrag", "720,50"),
                ("aktion", action),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .to_vec()
        };
        let (steps, rest) = from_fields(fields("pruefen"));
        assert_eq!(rest.len(), 2);
        assert_eq!(
            steps,
            [Step::new("2027-03", "700"), Step::new("2028-03", "720,50")]
        );
        assert_eq!(parse(&steps).unwrap()[1].1, 72_050);
        let (steps, _) = from_fields(fields("staffel-entfernen-0"));
        assert_eq!(steps, [Step::new("2028-03", "720,50")]);
    }

    #[test]
    fn converts_old_lines() {
        let steps = from_lines("2027-03 700,00\n2028-03 720\n03/2029: 745 €\n\n01.03.2030 1.760");
        let amounts: Vec<(String, i64)> = parse(&steps)
            .unwrap()
            .into_iter()
            .map(|(month, amount)| (month.iso_month(), amount))
            .collect();
        let expected = [
            ("2027-03", 70_000),
            ("2028-03", 72_000),
            ("2029-03", 74_500),
            ("2030-03", 176_000),
        ]
        .map(|(month, amount)| (month.to_owned(), amount));
        assert_eq!(amounts, expected);
        // Unlesbares bleibt sichtbar
        let steps = from_lines("März 700\n03/2027");
        assert_eq!(steps[0].monat, "März");
        let errors = parse(&steps).unwrap_err();
        assert!(errors[0].contains("„März“"), "{errors:?}");
        assert!(errors[1].contains("03/2027: bitte die Miete"), "{errors:?}");
    }
}
