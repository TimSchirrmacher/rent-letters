//! Zusammensetzung der Miete in den Schreiben zu Staffel- und Indexmiete: Grundmiete,
//! Vorauszahlung und beliebig viele Komponenten aus dem Formular (components.rs), vorbelegt mit
//! der Sollmiete der Eingangskontrolle. Beträge in Cent.
//!
//! Bei einer Vereinbarung sind Grundmiete und Vorauszahlung Eingaben, die Komponenten kommen
//! dazu. Bei Staffel-Erinnerung und Indexanpassung stehen Nettokaltmiete und Vorauszahlung fest,
//! die Komponenten teilen sie nur auf; der Rest ist die Grundmiete (Wohnung).
//!
//! `rent_check.amount_parts` kennt nur Komponenten der Einheit. Frei benannte Teile der
//! Nettokaltmiete zählen dort zur Wohnung, die Summe bleibt also richtig. Damit die Angabe nicht
//! verloren geht, steht sie im Vermerk der Sollmiete und in `rent_letters.compositions`, woher
//! sie das nächste Schreiben übernimmt.

use serde_json::{Value, json};

use crate::{
    components::{self, Component, UnitPart},
    contract::Contract,
    date::Date,
    form::{Input, Kind},
    format::{amount_input, euro, parse_amount},
    legal::{self, Amount, Charge, History, Part},
};

/// Miete mit ihren Teilen
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rent {
    /// Nettokaltmiete: Grundmiete und `parts`
    pub base: i64,
    /// Vorauszahlungen und Pauschalen zusammen, mit `charges`
    pub prepayment: i64,
    pub parts: Vec<Part>,
    pub charges: Vec<Charge>,
}

fn cents(text: &str) -> i64 {
    parse_amount(text, false).ok().flatten().unwrap_or(0)
}

impl Rent {
    /// Aus dem Formular, ungültige Beträge zählen 0 (die meldet [`check`])
    pub fn read(input: &Input) -> Self {
        let parts = input
            .komponenten
            .iter()
            .filter(|component| component.is_rent())
            .map(|component| Part {
                id: component.part_id(),
                name: component.bezeichnung.trim().to_owned(),
                rent: component.cents(),
            })
            .collect();
        let charges = input
            .komponenten
            .iter()
            .filter(|component| !component.is_rent())
            .map(|component| Charge {
                name: component.bezeichnung.trim().to_owned(),
                art: component.art.clone(),
                amount: component.cents(),
            })
            .collect();
        Self {
            base: cents(&input.grundmiete) + components::rent(&input.komponenten),
            prepayment: cents(&input.vorauszahlung) + components::charges(&input.komponenten),
            parts,
            charges,
        }
    }

    /// Aus der Eingangskontrolle: was vor `effective` gilt, die Vorauszahlung ab dann. Bei einer
    /// Staffel-Erinnerung die Aufteilung der Stufe.
    pub fn current(kind: Kind, history: &History, effective: Date) -> Option<Self> {
        let before = history.before(effective)?;
        let at = history.at(effective).unwrap_or(before);
        Some(Self {
            base: before.base,
            prepayment: at.prepayment,
            parts: if kind == Kind::Graduated {
                carried_parts(history, effective, i64::MAX, false)
            } else {
                before.parts.clone()
            },
            charges: at.charges.clone(),
        })
    }

    pub fn parts_total(&self) -> i64 {
        self.parts.iter().map(|part| part.rent).sum()
    }

    pub fn charges_total(&self) -> i64 {
        self.charges.iter().map(|charge| charge.amount).sum()
    }

    /// Ob eine Vereinbarung zu ihrem Beginn eine eigene Sollmiete braucht: andere Kaltmiete als
    /// bisher (`old_base`), andere Vorauszahlung oder andere Aufteilung. Ist ab dann schon eine
    /// andere Kaltmiete hinterlegt, bleibt diese, solange die Vereinbarung die Miete nicht ändert.
    pub fn needs_amount(
        &self,
        history: &History,
        effective: Date,
        old_base: i64,
        prepayment_changed: bool,
    ) -> bool {
        if self.base != old_base {
            return true;
        }
        let (Some(before), Some(at)) = (history.before(effective), history.at(effective)) else {
            return false;
        };
        at.base == self.base && (prepayment_changed || !self.same_split(before))
    }

    fn same_split(&self, amount: &Amount) -> bool {
        self.parts.len() == amount.parts.len()
            && self.charges.len() == amount.charges.len()
            && self.parts.iter().all(|part| {
                amount
                    .parts
                    .iter()
                    .any(|other| other.is_same(part) && other.rent == part.rent)
            })
            && self
                .charges
                .iter()
                .all(|charge| amount.charges.contains(charge))
    }
}

impl Input {
    /// Belegt die Zusammensetzung mit den Werten des Mietverhältnisses: bei einem neuen
    /// Schreiben und bei einem gespeicherten aus der Zeit, als es die Felder noch nicht gab.
    pub fn fill_composition(&mut self, kind: Kind, contract: &Contract) {
        if !kind.has_composition() || self.zusammensetzung == "ja" {
            return;
        }
        let month = match kind {
            Kind::Index => Date::parse(&self.zugang).map(legal::index_effective),
            _ => Date::parse_month(&self.ab).or_else(|| {
                self.stufen
                    .iter()
                    .find_map(|step| Date::parse_month(&step.monat))
            }),
        }
        .unwrap_or_else(|| contract.today.first_of_month().add_months(1));
        let Some(rent) = Rent::current(kind, &contract.history, month) else {
            return;
        };
        self.grundmiete = amount_input(rent.base - rent.parts_total().min(rent.base));
        self.vorauszahlung = amount_input(rent.prepayment - rent.charges_total());
        self.komponenten = rent
            .parts
            .iter()
            .map(|part| Component {
                bezeichnung: part.name.clone(),
                betrag: amount_input(part.rent),
                art: "kalt".into(),
                teil: part.id.map(|id| id.to_string()).unwrap_or_default(),
            })
            .chain(rent.charges.iter().map(|charge| Component {
                bezeichnung: charge.name.clone(),
                betrag: amount_input(charge.amount),
                art: charge.art.clone(),
                teil: String::new(),
            }))
            .collect();
        self.zusammensetzung = "ja".into();
    }
}

/// Prüft Grundmiete, Vorauszahlung und Komponenten aus dem Formular
pub fn check(kind: Kind, input: &Input, unit_parts: &[UnitPart], errors: &mut Vec<String>) {
    if kind.is_agreement() {
        match parse_amount(&input.grundmiete, false) {
            Ok(Some(amount)) if amount > 0 => {}
            Ok(Some(_)) => errors.push("Die Grundmiete muss größer als 0 sein.".into()),
            Ok(None) => errors.push("Grundmiete fehlt.".into()),
            Err(message) => errors.push(format!("Grundmiete: {message}.")),
        }
        if let Err(message) = parse_amount(&input.vorauszahlung, false) {
            errors.push(format!("Vorauszahlung: {message}."));
        }
    }
    components::check(&input.komponenten, unit_parts, errors);
    let mut seen = Vec::new();
    for component in input.komponenten.iter().filter(|c| c.is_rent()) {
        let Some(id) = component.part_id() else {
            continue;
        };
        match unit_parts.iter().find(|part| part.id == id) {
            None => errors.push(format!(
                "Komponente „{}“: Die Komponente der Einheit gibt es nicht mehr.",
                component.bezeichnung
            )),
            Some(part) if seen.contains(&id) => errors.push(format!(
                "Die Komponente der Einheit „{}“ ist zweimal gewählt. Bitte die Beträge zusammenfassen.",
                part.name
            )),
            Some(_) => seen.push(id),
        }
    }
}

/// Zeilen einer Aufstellung bisher und neu: erst der Rest (`rest`), dann jeder Teil von `new`,
/// am Ende entfallene. Leer ohne Teile. Die Summe ist immer `old_total` und `new_total`.
///
/// `same`: Die Miete bleibt, die Teile beschreiben sie nur genauer. Was es bisher nicht als Teil
/// gab, steckte dann schon im Rest und steht auch bisher mit seinem Betrag da.
pub fn rows(
    rest: &str,
    (old_total, old): (i64, &[Part]),
    (new_total, new): (i64, &[Part]),
    same: bool,
) -> Vec<(String, i64, i64)> {
    let mut left: Vec<&Part> = old.iter().collect();
    let mut list: Vec<(String, Option<i64>, i64)> = new
        .iter()
        .map(|part| {
            let before = left
                .iter()
                .position(|other| other.is_same(part))
                .map(|index| left.remove(index).rent);
            (part.name.clone(), before, part.rent)
        })
        .collect();
    if !same {
        list.extend(
            left.iter()
                .map(|part| (part.name.clone(), Some(part.rent), 0)),
        );
    }
    if list.is_empty() {
        return Vec::new();
    }
    let before: i64 = list.iter().map(|row| row.1.unwrap_or(row.2)).sum();
    let specified = same && before <= old_total;
    let list: Vec<(String, i64, i64)> = list
        .into_iter()
        .map(|(name, before, after)| {
            let before = before.unwrap_or(if specified { after } else { 0 });
            (name, before, after)
        })
        .collect();
    let old_rest = old_total - list.iter().map(|row| row.1).sum::<i64>();
    let new_rest = new_total - list.iter().map(|row| row.2).sum::<i64>();
    std::iter::once((rest.to_owned(), old_rest, new_rest))
        .chain(list)
        .collect()
}

/// Vorauszahlung und Pauschalen bisher und neu, je Posten eine Zeile, ohne Posten mit 0
pub fn charge_rows(
    old: (i64, &[Charge]),
    new: (i64, &[Charge]),
    language: &str,
) -> Vec<(String, i64, i64)> {
    let rest = if language == "en" {
        "Advance payment for service charges"
    } else {
        "Vorauszahlung auf die Betriebskosten"
    };
    let lines = |charges: &[Charge]| -> Vec<Part> {
        charges
            .iter()
            .map(|charge| Part {
                id: None,
                name: charge.label(language),
                rent: charge.amount,
            })
            .collect()
    };
    let (old_lines, new_lines) = (lines(old.1), lines(new.1));
    let mut list = rows(
        rest,
        (old.0, &old_lines),
        (new.0, &new_lines),
        old.0 == new.0,
    );
    if list.is_empty() {
        list.push((rest.to_owned(), old.0, new.0));
    }
    list.retain(|row| row.1 != 0 || row.2 != 0);
    list
}

/// Aufteilung einer neuen Sollmiete auf die Komponenten: die einer schon hinterlegten
/// Sollmiete im selben Monat, sonst die der vorigen, bei einer Indexmiete im selben Verhältnis
/// wie die Kaltmiete angepasst. Leer, wenn es keine gibt oder sie die Kaltmiete übersteigt.
pub fn carried_parts(history: &History, month: Date, base: i64, scale: bool) -> Vec<Part> {
    if !scale
        && let Some(existing) = history.amounts.iter().find(|amount| amount.from == month)
        && !existing.parts.is_empty()
    {
        return existing.parts.clone();
    }
    let Some(previous) = history.before(month) else {
        return Vec::new();
    };
    let parts = if scale {
        scaled(&previous.parts, previous.base, base)
    } else {
        previous.parts.clone()
    };
    if parts.iter().map(|part| part.rent).sum::<i64>() > base {
        return Vec::new();
    }
    parts
}

/// Teile im selben Verhältnis angepasst wie die Kaltmiete
pub fn scaled(parts: &[Part], old_base: i64, new_base: i64) -> Vec<Part> {
    parts
        .iter()
        .map(|part| Part {
            rent: if old_base > 0 {
                legal::indexed(part.rent, old_base, new_base)
            } else {
                part.rent
            },
            ..part.clone()
        })
        .collect()
}

/// Zusatz zum Vermerk der Sollmiete: was rent-check nicht einzeln führt, z. B.
/// „[Zusammensetzung: Garage 40,00 €, Kabel (Pauschale) 10,00 €]“, sonst leer
pub fn note(parts: &[Part], charges: &[Charge]) -> String {
    let items: Vec<String> = parts
        .iter()
        .filter(|part| part.id.is_none())
        .map(|part| (part.name.clone(), part.rent))
        .chain(
            charges
                .iter()
                .map(|charge| (charge.label("de"), charge.amount)),
        )
        // Die Klammer begrenzt den Zusatz, beim nächsten Hinterlegen wird er ersetzt
        .map(|(name, amount)| format!("{} {}", name.replace(['[', ']'], ""), euro(amount)))
        .collect();
    if items.is_empty() {
        String::new()
    } else {
        format!("[Zusammensetzung: {}]", items.join(", "))
    }
}

/// Eine Zeile aus `rent_letters.compositions`
pub struct Stored {
    pub from: Date,
    pub base: i64,
    pub prepayment: i64,
    pub items: Value,
}

/// Frei benannte Teile und die Teile der Vorauszahlung für `rent_letters.compositions`
pub fn items(parts: &[Part], charges: &[Charge]) -> Value {
    parts
        .iter()
        .filter(|part| part.id.is_none())
        .map(|part| json!({ "name": part.name, "art": "kalt", "betrag": part.rent }))
        .chain(charges.iter().map(
            |charge| json!({ "name": charge.name, "art": charge.art, "betrag": charge.amount }),
        ))
        .collect()
}

/// Ergänzt die Sollmieten (nach Monat aufsteigend) um die gespeicherten frei benannten Teile.
/// Eine spätere Sollmiete ohne eigene Zeile, etwa mit neuer Vorauszahlung, übernimmt sie,
/// solange ihr Betrag derselbe ist. Passt der Betrag nicht mehr, zählen sie nicht.
pub fn attach(amounts: &mut [Amount], stored: &[Stored]) {
    let mut free: (i64, Vec<Part>) = (0, Vec::new());
    let mut charges: (i64, Vec<Charge>) = (0, Vec::new());
    for amount in amounts {
        if let Some(row) = stored.iter().find(|row| row.from == amount.from) {
            free = (row.base, Vec::new());
            charges = (row.prepayment, Vec::new());
            for item in row.items.as_array().into_iter().flatten() {
                let (Some(name), Some(art), Some(value)) = (
                    item["name"].as_str(),
                    item["art"].as_str(),
                    item["betrag"].as_i64(),
                ) else {
                    continue;
                };
                if art == "kalt" {
                    free.1.push(Part {
                        id: None,
                        name: name.to_owned(),
                        rent: value,
                    });
                } else {
                    charges.1.push(Charge {
                        name: name.to_owned(),
                        art: art.to_owned(),
                        amount: value,
                    });
                }
            }
        }
        if free.0 != amount.base {
            free.1.clear();
        }
        if charges.0 != amount.prepayment {
            charges.1.clear();
        }
        // Inzwischen als Komponente der Einheit angelegt und dort aufgeteilt
        let new: Vec<Part> = free
            .1
            .iter()
            .filter(|part| !amount.parts.iter().any(|other| other.is_same(part)))
            .cloned()
            .collect();
        if amount.parts_total() + new.iter().map(|part| part.rent).sum::<i64>() <= amount.base {
            amount.parts.extend(new);
        }
        amount.charges.clone_from(&charges.1);
    }
}

/// Summen unter den Zeilen im Formular, als Text
pub fn summary(kind: Kind, input: &Input, contract: &Contract) -> Vec<(String, String)> {
    let mut rent = Rent::read(input);
    let mut list = Vec::new();
    if !kind.is_agreement() {
        // Fest: die Nettokaltmiete der Stufe, beim Index die bisherige
        let month = match kind {
            Kind::Index => Date::parse(&input.zugang).map(legal::index_effective),
            _ => Date::parse_month(&input.ab),
        };
        let Some(month) = month else {
            return list;
        };
        let history = &contract.history;
        let step = history
            .amounts
            .iter()
            .find(|amount| amount.from == month)
            .filter(|_| kind == Kind::Graduated);
        rent.base = match (step, history.before(month)) {
            (Some(step), _) => step.base,
            (None, _) if kind == Kind::Graduated => cents(&input.neue_kaltmiete),
            (None, Some(before)) => before.base,
            (None, None) => return list,
        };
        rent.prepayment = history.at(month).map_or(0, |amount| amount.prepayment);
        list.push((
            "Grundmiete (Rest)".into(),
            euro(rent.base - rent.parts_total()),
        ));
    }
    list.push(("Nettokaltmiete".into(), euro(rent.base)));
    list.push((
        "Vorauszahlungen und Pauschalen".into(),
        euro(rent.prepayment),
    ));
    list.push(("Gesamt".into(), euro(rent.base + rent.prepayment)));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: Option<i32>, name: &str, rent: i64) -> Part {
        Part {
            id,
            name: name.into(),
            rent,
        }
    }

    fn row(name: &str, old: i64, new: i64) -> (String, i64, i64) {
        (name.to_owned(), old, new)
    }

    #[test]
    fn rows_add_up() {
        let old = [part(Some(7), "Stellplatz 3", 4_000)];
        let new = [
            part(Some(7), "Stellplatz", 4_000),
            part(None, "Küche", 2_000),
        ];
        // Nur genauer aufgeteilt: Die Küche steckte schon in der Miete
        assert_eq!(
            rows("Wohnung", (68_000, &old), (68_000, &new), true),
            [
                row("Wohnung", 62_000, 62_000),
                row("Stellplatz", 4_000, 4_000),
                row("Küche", 2_000, 2_000)
            ]
        );
        // Neu vereinbart: Die Küche kommt dazu
        assert_eq!(
            rows("Wohnung", (68_000, &old), (70_000, &new), false)[2],
            row("Küche", 0, 2_000)
        );
        // Entfallen
        assert_eq!(
            rows("Wohnung", (68_000, &old), (64_000, &[]), false),
            [
                row("Wohnung", 64_000, 64_000),
                row("Stellplatz 3", 4_000, 0)
            ]
        );
        // Passt nicht in die bisherige Miete: bisher 0 statt eines negativen Rests
        let large = [part(None, "Garage", 90_000)];
        let list = rows("Wohnung", (68_000, &[]), (95_000, &large), true);
        assert_eq!(list[0], row("Wohnung", 68_000, 5_000));
        assert!(rows("Wohnung", (1, &[]), (1, &[]), true).is_empty());
    }

    #[test]
    fn charges_are_listed_one_by_one() {
        let flat = [Charge {
            name: "Kabel".into(),
            art: "pauschale".into(),
            amount: 1_000,
        }];
        assert_eq!(
            charge_rows((20_000, &[]), (20_000, &flat), "de"),
            [
                row("Vorauszahlung auf die Betriebskosten", 19_000, 19_000),
                row("Kabel (Pauschale)", 1_000, 1_000)
            ]
        );
        assert_eq!(charge_rows((0, &[]), (0, &[]), "de"), []);
        assert_eq!(
            note(
                &[part(Some(1), "Küche", 1), part(None, "Ga[r]age", 4_000)],
                &flat
            ),
            "[Zusammensetzung: Garage 40,00\u{a0}€, Kabel (Pauschale) 10,00\u{a0}€]"
        );
        assert_eq!(note(&[part(Some(1), "Küche", 1)], &[]), "");
    }

    #[test]
    fn stored_parts_follow_unchanged_amounts() {
        let contract = crate::form::sample::contract();
        let mut amounts = contract.history.amounts;
        let flat = Charge {
            name: "Kabel".into(),
            art: "pauschale".into(),
            amount: 1_000,
        };
        // Ab 06/2023 680 € mit Garage, ab 07/2024 andere Vorauszahlung, ab 06/2027 720 €
        let stored = [Stored {
            from: amounts[1].from,
            base: 68_000,
            prepayment: 18_000,
            items: items(
                &[
                    part(Some(7), "Stellplatz 3", 1),
                    part(None, "Garage", 4_000),
                ],
                std::slice::from_ref(&flat),
            ),
        }];
        attach(&mut amounts, &stored);
        assert!(amounts[0].parts.is_empty());
        assert_eq!(amounts[1].parts, [part(None, "Garage", 4_000)]);
        assert_eq!(amounts[1].charges, [flat]);
        assert_eq!(amounts[2].parts, [part(None, "Garage", 4_000)]);
        assert!(amounts[2].charges.is_empty());
        assert!(amounts[3].parts.is_empty());
        // Später als Komponente der Einheit geführt: nicht doppelt
        amounts[1].parts = vec![part(Some(9), "garage", 4_500)];
        attach(&mut amounts[1..2], &stored);
        assert_eq!(amounts[1].parts, [part(Some(9), "garage", 4_500)]);
    }
}
