//! Weitere Komponenten der Miete neben Grundmiete und Vorauszahlungen, beliebig viele: je eine
//! Bezeichnung, ein Betrag und die Einordnung (Teil der Nettokaltmiete, Betriebskosten-
//! vorauszahlung oder -pauschale), dazu wahlweise die Komponente der Einheit aus
//! `properties.unit_parts`, wie sie rent-check in `rent_check.amount_parts` führt.
//!
//! Für die Eingangskontrolle gilt: Nettokaltmiete = Kaltmiete der Sollmiete (`base_rent`),
//! Vorauszahlungen und Pauschalen = Vorauszahlung (`prepayment`), eine Komponente mit
//! Komponente der Einheit = ihr Anteil an der Kaltmiete (`amount_parts`).
//!
//! Kopie aus lease-contracts, zusammen mit `templates/component_row.html`,
//! `static/komponenten.js` und den Klassen `.komponenten` in `static/app.css`. Die Rechnung
//! dazu steht in rent.rs.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::format::parse_amount;

/// Einordnungen: Wert im Formular, Beschriftung im Formular, Bezeichnung im Schreiben
pub const KINDS: [(&str, &str, &str); 3] = [
    ("kalt", "Nettokaltmiete", "Zuschlag"),
    (
        "vorauszahlung",
        "Betriebskostenvorauszahlung",
        "Vorauszahlung",
    ),
    ("pauschale", "Betriebskostenpauschale", "Pauschale"),
];

/// Präfix der Formularfelder: `komponente_bezeichnung`, `_betrag`, `_art`, `_teil`, je Zeile
/// in dieser Reihenfolge
pub const FIELD: &str = "komponente_";

/// Wert von `aktion` für eine neue leere Zeile (ohne JavaScript)
pub const ADD: &str = "komponente-neu";

/// Präfix von `aktion` zum Entfernen der Zeile mit dem Index dahinter (ohne JavaScript)
pub const REMOVE: &str = "komponente-entfernen-";

/// Eine Komponente, als Text wie eingegeben
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Component {
    /// z. B. „Garage 1“, „Einbauküche“, „Betriebskostenpauschale“
    pub bezeichnung: String,
    pub betrag: String,
    /// "kalt", "vorauszahlung" oder "pauschale" (siehe [`KINDS`]); leer zählt wie "kalt"
    pub art: String,
    /// ID der Komponente der Einheit (`properties.unit_parts`), leer ohne
    pub teil: String,
}

/// Komponente der Einheit zur Auswahl: ID und Name
#[derive(Clone, Debug, Default)]
pub struct UnitPart {
    pub id: i32,
    pub name: String,
}

impl Component {
    /// Eine neue leere Zeile
    pub fn empty() -> Self {
        Self {
            art: "kalt".into(),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        [&self.bezeichnung, &self.betrag, &self.teil]
            .iter()
            .all(|text| text.trim().is_empty())
    }

    /// Gehört zur Nettokaltmiete (Miete ohne Betriebskosten)
    pub fn is_rent(&self) -> bool {
        matches!(self.art.as_str(), "" | "kalt")
    }

    /// Betrag in Cent, ungültig oder leer 0
    pub fn cents(&self) -> i64 {
        parse_amount(&self.betrag, false)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn part_id(&self) -> Option<i32> {
        self.teil.trim().parse().ok()
    }
}

/// Liest die Zeilen aus den Formularfeldern und gibt die übrigen Felder zurück. Leere Zeilen
/// fallen weg, ebenso die Zeile, die `aktion` entfernt.
pub fn from_fields(fields: Vec<(String, String)>) -> (Vec<Component>, Vec<(String, String)>) {
    let mut columns: [Vec<String>; 4] = Default::default();
    let mut rest = Vec::new();
    let mut removed = None;
    for (key, value) in fields {
        let column = match key.strip_prefix(FIELD) {
            Some("bezeichnung") => 0,
            Some("betrag") => 1,
            Some("art") => 2,
            Some("teil") => 3,
            _ => {
                if key == "aktion" {
                    removed = value
                        .strip_prefix(REMOVE)
                        .and_then(|index| index.parse::<usize>().ok());
                }
                rest.push((key, value));
                continue;
            }
        };
        columns[column].push(value.trim().to_owned());
    }
    let [names, amounts, kinds, parts] = columns;
    let rows = names.len().max(amounts.len());
    let cell = |column: &Vec<String>, index: usize| column.get(index).cloned().unwrap_or_default();
    let components = (0..rows)
        .filter(|index| Some(*index) != removed)
        .map(|index| Component {
            bezeichnung: cell(&names, index),
            betrag: cell(&amounts, index),
            art: cell(&kinds, index),
            teil: cell(&parts, index),
        })
        .filter(|component| !component.is_empty())
        .collect();
    (components, rest)
}

/// Ohne Bezeichnung den Namen der gewählten Komponente der Einheit eintragen
pub fn fill_names(components: &mut [Component], parts: &[UnitPart]) {
    for component in components {
        if component.bezeichnung.is_empty()
            && let Some(part) = parts.iter().find(|p| Some(p.id) == component.part_id())
        {
            component.bezeichnung.clone_from(&part.name);
        }
    }
}

/// Summe der Komponenten, die zur Nettokaltmiete gehören, in Cent
pub fn rent(components: &[Component]) -> i64 {
    components
        .iter()
        .filter(|c| c.is_rent())
        .map(Component::cents)
        .sum()
}

/// Summe der Vorauszahlungen und Pauschalen unter den Komponenten, in Cent
pub fn charges(components: &[Component]) -> i64 {
    components
        .iter()
        .filter(|c| !c.is_rent())
        .map(Component::cents)
        .sum()
}

/// Prüft die Komponenten und gibt sie für die Vorlage zurück: `name`, `betrag` (Cent), `art`,
/// `art_text` (z. B. „Zuschlag“), `teil` (Name der Komponente der Einheit oder leer)
pub fn check(components: &[Component], parts: &[UnitPart], errors: &mut Vec<String>) -> Vec<Value> {
    let mut list = Vec::new();
    for component in components.iter().filter(|c| !c.is_empty()) {
        let name = component.bezeichnung.trim();
        let label = if name.is_empty() {
            "Komponente ohne Bezeichnung".to_owned()
        } else {
            format!("Komponente „{name}“")
        };
        if name.is_empty() {
            errors.push(format!("{label}: bitte eine Bezeichnung angeben."));
        } else if name.chars().count() > 100 {
            errors.push(format!("{label}: höchstens 100 Zeichen."));
        }
        let cents = match parse_amount(&component.betrag, false) {
            Ok(Some(cents)) => cents,
            Ok(None) => {
                errors.push(format!("{label}: bitte einen Betrag angeben."));
                0
            }
            Err(message) => {
                errors.push(format!("{label}: {message}."));
                0
            }
        };
        let art = if component.art.is_empty() {
            "kalt"
        } else {
            component.art.as_str()
        };
        let Some((_, _, text)) = KINDS.iter().find(|(value, ..)| *value == art) else {
            errors.push(format!("{label}: bitte die Einordnung wählen."));
            continue;
        };
        let part = parts
            .iter()
            .find(|p| Some(p.id) == component.part_id())
            .map(|p| p.name.as_str())
            .unwrap_or_default();
        list.push(json!({
            "name": name,
            "betrag": cents,
            "art": art,
            "art_text": text,
            "teil": part,
        }));
    }
    list
}

/// Eine Zeile im Formular
pub struct Row {
    pub component: Component,
    /// Wert von `aktion` zum Entfernen ohne JavaScript
    pub remove: String,
}

/// Die Zeilen des Formulars, mit `extra` einer leeren am Ende
pub fn rows(components: &[Component], extra: bool) -> Vec<Row> {
    components
        .iter()
        .cloned()
        .chain(extra.then(Component::empty))
        .enumerate()
        .map(|(index, component)| Row {
            component,
            remove: format!("{REMOVE}{index}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn reads_rows_from_form() {
        let (components, rest) = from_fields(fields(&[
            ("grundmiete", "700"),
            ("komponente_bezeichnung", "Garage"),
            ("komponente_betrag", "40"),
            ("komponente_art", "kalt"),
            ("komponente_teil", "7"),
            ("komponente_bezeichnung", ""),
            ("komponente_betrag", ""),
            ("komponente_art", "kalt"),
            ("komponente_teil", ""),
            ("komponente_bezeichnung", " Pauschale "),
            ("komponente_betrag", "30,50"),
            ("komponente_art", "pauschale"),
            ("komponente_teil", ""),
            ("aktion", "speichern"),
        ]));
        assert_eq!(rest.len(), 2);
        assert_eq!(components.len(), 2);
        assert_eq!(components[0].part_id(), Some(7));
        assert_eq!(components[1].bezeichnung, "Pauschale");
        assert_eq!((rent(&components), charges(&components)), (4_000, 3_050));
        // Entfernen der ersten Zeile
        let (components, _) = from_fields(fields(&[
            ("komponente_bezeichnung", "Garage"),
            ("komponente_betrag", "40"),
            ("komponente_bezeichnung", "Küche"),
            ("komponente_betrag", "20"),
            ("aktion", "komponente-entfernen-0"),
        ]));
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].bezeichnung, "Küche");
        assert!(components[0].is_rent());
    }

    #[test]
    fn checks_rows() {
        let parts = [UnitPart {
            id: 3,
            name: "Garage 1".into(),
        }];
        let mut components = vec![
            Component {
                betrag: "40".into(),
                art: "kalt".into(),
                teil: "3".into(),
                ..Component::default()
            },
            Component {
                bezeichnung: "Strom".into(),
                art: "vorauszahlung".into(),
                ..Component::default()
            },
            Component {
                bezeichnung: "Küche".into(),
                betrag: "x".into(),
                art: "irgendwas".into(),
                ..Component::default()
            },
        ];
        fill_names(&mut components, &parts);
        assert_eq!(components[0].bezeichnung, "Garage 1");
        let mut errors = Vec::new();
        let list = check(&components, &parts, &mut errors);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["teil"], "Garage 1");
        assert_eq!(list[0]["art_text"], "Zuschlag");
        let text = errors.join("\n");
        for expected in [
            "„Strom“: bitte einen Betrag",
            "kein gültiger Betrag",
            "Einordnung",
        ] {
            assert!(text.contains(expected), "{expected} fehlt in {text}");
        }
    }
}
