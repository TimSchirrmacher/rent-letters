//! Anstehende Mietanpassungen je Mietverhältnis für den Aufgaben-Service (tasks): die Erinnerung
//! an die nächste Stufe einer Staffelmiete, die nächste Anpassung einer Indexmiete und bei
//! Wohnungen die Prüfung einer Erhöhung bis zur ortsüblichen Vergleichsmiete. Die Fristen kommen
//! aus legal.rs, so wie für die Übersicht und die Automatik.
//!
//! Steht in rent_letters.due, eine Zeile je Mietverhältnis, Art und Anlass. Der Anlass bleibt
//! gleich, bis die Miete sich ändert (Monat der Stufe, bei Index- und Vergleichsmiete der Monat,
//! seit dem die Kaltmiete unverändert ist), damit tasks eine erledigte Aufgabe nicht neu anlegt.
//! Ist das passende Schreiben erzeugt, fällt die Zeile weg. Die Prüfung der Vergleichsmiete legt
//! tasks ein Jahr nach dem Abhaken wieder vor (repeat_months). Neu berechnet beim Start, alle zehn
//! Minuten und nach dem Erzeugen oder Löschen eines Schreibens.

use std::time::Duration;

use serde_json::json;
use tokio_postgres::GenericClient;

use crate::{
    auto::{self, Settings},
    contract::{self, Active},
    date::Date,
    form::Kind,
    legal::{self, History},
    web::{AppError, Shared},
};

/// Ist eine Erhöhung bis zur Vergleichsmiete geprüft, aber nicht verlangt, steht die nächste
/// Prüfung nach einem Jahr an.
const REVIEW_MONTHS: i32 = 12;

/// Was bei einem Mietverhältnis als Nächstes ansteht
#[derive(Debug, PartialEq, Eq)]
pub struct Due {
    pub kind: Kind,
    /// Anlass: Monat der Stufe, sonst Monat, seit dem die Kaltmiete unverändert ist
    pub occasion: Date,
    /// Fällig am: Staffel: Erinnerung beim Mieter einen Monat vor der Stufe (wie `send_by`
    /// der Schreiben), Index: letzter Tag für den Zugang zur frühestmöglichen Anpassung,
    /// Vergleichsmiete: erster Tag, an dem das Verlangen zugehen darf
    pub due: Date,
    /// Zugang frühestens ab
    pub from: Date,
    /// Neue Miete frühestens ab (Monat)
    pub effective: Date,
    /// Zusatz wie „nach der Staffel“
    pub note: String,
}

/// Das Nächste, was bei einem Mietverhältnis ansteht. `letters`: Art und Wirkungsmonat der
/// Schreiben zu diesem Mietverhältnis. `residential`: Wohnung, nur dort gilt § 558 BGB.
pub fn next_due(
    history: &History,
    today: Date,
    residential: bool,
    letters: &[(Kind, Date)],
) -> Option<Due> {
    let month = today.first_of_month().max(history.start);
    if history.kind_at(month) == "graduated" {
        // Vereinbarte Stufe: Erinnerung, die Miete selbst steht schon fest
        if let Some(step) = history
            .next_change(month)
            .filter(|amount| amount.reason == "graduated")
        {
            let step = step.from;
            let written = letters
                .iter()
                .any(|(kind, effective)| *kind == Kind::Graduated && *effective == step);
            return (!written).then(|| Due {
                kind: Kind::Graduated,
                occasion: step,
                due: step.add_months(-1),
                from: step.add_months(-1),
                effective: step,
                note: String::new(),
            });
        }
    }
    let possibility = history.next_possible(today)?;
    let written = |wanted: Kind| {
        letters
            .iter()
            .any(|(kind, effective)| *kind == wanted && *effective > possibility.since)
    };
    if possibility.kind == "index" {
        // Frühestmögliche Anpassung ein Jahr nach der letzten Änderung, bei einer erst später
        // beginnenden Indexmiete ab deren Beginn. Anders als `possibility.effective` nicht vom
        // heutigen Tag abhängig, damit der Termin stehen bleibt, auch wenn er verstrichen ist.
        let start = history
            .terms
            .iter()
            .find(|term| term.from > today.first_of_month())
            .map_or(possibility.since, |term| term.from);
        let effective = possibility.since.add_months(12).max(start);
        let from = effective.add_months(-2);
        return (!written(Kind::Index)).then(|| Due {
            kind: Kind::Index,
            occasion: possibility.since,
            due: from.last_of_month(),
            from,
            effective,
            note: possibility.note,
        });
    }
    if !residential || written(Kind::Comparable) {
        return None;
    }
    Some(Due {
        kind: Kind::Comparable,
        occasion: possibility.since,
        due: possibility.send,
        from: possibility.send,
        effective: legal::comparable_effective(possibility.send)
            .max(possibility.since.add_months(15)),
        note: possibility.note,
    })
}

/// Titel und Notiz der Aufgabe
pub fn describe(due: &Due, tenant: &str, place: &str, settings: &Settings) -> (String, String) {
    let place = if place.is_empty() {
        String::new()
    } else {
        format!("{place}. ")
    };
    match due.kind {
        Kind::Graduated => {
            let mut note = format!(
                "{place}Erinnerung an die Stufe ab {} bis {} beim Mieter.",
                due.effective.short_month(),
                due.due
            );
            if settings.graduated {
                let lead = i64::from(settings.graduated_lead_days);
                note.push_str(&format!(
                    " Die Automatik erzeugt das Schreiben ab {}.",
                    due.effective.add_days(-lead)
                ));
            }
            (
                format!(
                    "Staffel-Erinnerung an {tenant}: Stufe {}",
                    due.effective.short_month()
                ),
                note,
            )
        }
        Kind::Index => {
            let mut note = format!(
                "{place}Kaltmiete unverändert seit {}. Anpassung frühestens ab {}, dafür Zugang \
                 der Erklärung zwischen {} und {}; später zugegangen wirkt sie ab dem \
                 übernächsten Monat.",
                due.occasion.short_month(),
                due.effective.short_month(),
                due.from,
                due.due
            );
            if settings.indexed {
                let lead = i64::from(settings.index_lead_days);
                note.push_str(&format!(
                    " Die Automatik erzeugt das Schreiben ab {}, wenn der Index gestiegen ist.",
                    due.due.add_days(-lead)
                ));
            }
            (format!("Indexanpassung {tenant} erklären"), note)
        }
        _ => {
            let after = if due.note.is_empty() {
                String::new()
            } else {
                format!(" ({})", due.note)
            };
            (
                format!("Vergleichsmiete {tenant} prüfen"),
                format!(
                    "{place}Kaltmiete unverändert seit {}{after}. Erhöhungsverlangen ab {} \
                     möglich, wirksam frühestens ab {} (dritter Monat nach Zugang).",
                    due.occasion.short_month(),
                    due.from,
                    due.effective.short_month()
                ),
            )
        }
    }
}

/// Startet die Läufe im Hintergrund
pub fn spawn(state: Shared) {
    tokio::spawn(async move {
        loop {
            refresh_logged(&state).await;
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });
}

/// Ein Lauf, Fehler stehen nur im Log
pub async fn refresh_logged(state: &Shared) {
    if let Err(error) = refresh(state).await {
        eprintln!("Anstehende Mietanpassungen nicht berechnet: {error}");
    }
}

async fn refresh(state: &Shared) -> Result<(), AppError> {
    let mut db = state.db().await?;
    // Ohne Leserecht auf die Mietverhältnisse bleibt der letzte Stand stehen
    let Some(active) = contract::active(&**db).await? else {
        return Ok(());
    };
    let settings = auto::settings(&**db).await?;
    let today = today(&**db).await?;
    let letters: Vec<(i32, Kind, Date)> = db
        .query(
            "SELECT contract_id, kind, to_char(effective_month, 'YYYY-MM-DD')
             FROM rent_letters.letters",
            &[],
        )
        .await?
        .iter()
        .filter_map(|row| {
            Some((
                row.get(0),
                Kind::from_code(row.get(1))?,
                Date::parse(row.get(2))?,
            ))
        })
        .collect();
    let rows: Vec<Row> = active
        .iter()
        .filter_map(|item| row(item, &letters, today, &settings))
        .collect();
    let tx = db.transaction().await?;
    let mut keys = Vec::new();
    for row in &rows {
        tx.execute(
            "INSERT INTO rent_letters.due AS d
                 (kind, ref_id, occasion, title, note, due_date, links, repeat_months)
             VALUES ($1, $2, $3, $4, $5, $6::text::date, $7, $8)
             ON CONFLICT (kind, ref_id, occasion) DO UPDATE
             SET title = excluded.title, note = excluded.note, due_date = excluded.due_date,
                 links = excluded.links, updated_at = now()
             WHERE (d.title, d.note, d.due_date, d.links)
                   IS DISTINCT FROM (excluded.title, excluded.note, excluded.due_date,
                                     excluded.links)",
            &[
                &row.kind,
                &row.contract,
                &row.occasion,
                &row.title,
                &row.note,
                &row.due,
                &row.links,
                &row.repeat,
            ],
        )
        .await?;
        keys.push(format!("{}:{}:{}", row.kind, row.contract, row.occasion));
    }
    tx.execute(
        "DELETE FROM rent_letters.due WHERE NOT (kind || ':' || ref_id || ':' || occasion = ANY($1))",
        &[&keys],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Eine Zeile in rent_letters.due
struct Row {
    kind: &'static str,
    contract: i32,
    /// JJJJ-MM
    occasion: String,
    title: String,
    note: String,
    due: String,
    links: serde_json::Value,
    /// Wiedervorlage so viele Monate nach dem Abhaken
    repeat: Option<i32>,
}

fn row(
    item: &Active,
    letters: &[(i32, Kind, Date)],
    today: Date,
    settings: &Settings,
) -> Option<Row> {
    let own: Vec<(Kind, Date)> = letters
        .iter()
        .filter(|(contract, _, _)| *contract == item.id)
        .map(|(_, kind, effective)| (*kind, *effective))
        .collect();
    // Ohne verknüpfte Einheit wie eine Wohnung behandeln, die Übersicht tut das auch
    let residential = matches!(item.unit_kind.as_str(), "apartment" | "");
    let due = next_due(&item.history, today, residential, &own)?;
    let place = [item.unit.as_str(), item.property.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let (title, note) = describe(&due, &item.tenant, &place, settings);
    Some(Row {
        kind: due.kind.code(),
        repeat: (due.kind == Kind::Comparable).then_some(REVIEW_MONTHS),
        contract: item.id,
        occasion: due.occasion.iso_month(),
        title,
        note,
        due: due.due.iso(),
        links: json!([
            {
                "label": "Schreiben erstellen",
                "href": format!("/objekte/schreiben/neu?vertrag={}&art={}", item.id, due.kind.slug()),
            },
            {
                "label": "Mietverhältnis",
                "href": format!("/eingang/vertraege/{}", item.id),
            },
        ]),
    })
}

async fn today(db: &impl GenericClient) -> Result<Date, AppError> {
    let row = db
        .query_one("SELECT to_char(current_date, 'YYYY-MM-DD')", &[])
        .await?;
    Date::parse(row.get(0)).ok_or_else(|| anyhow::anyhow!("Datum der Datenbank unlesbar").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legal::{Amount, Term};

    fn d(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    fn amount(from: &str, base: i64, reason: &str) -> Amount {
        Amount {
            from: d(from),
            base,
            prepayment: 20_000,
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

    fn history(amounts: Vec<Amount>, terms: Vec<Term>) -> History {
        History {
            start: amounts[0].from,
            end: None,
            amounts,
            terms,
        }
    }

    fn settings() -> Settings {
        Settings {
            graduated: true,
            graduated_lead_days: 60,
            indexed: false,
            index_lead_days: 30,
            last_run: String::new(),
            last_result: String::new(),
        }
    }

    #[test]
    fn graduated_step_until_letter_exists() {
        let h = history(
            vec![
                amount("2025-03-01", 80_000, "contract"),
                amount("2026-03-01", 82_000, "graduated"),
                amount("2027-03-01", 84_000, "graduated"),
            ],
            vec![term("graduated", "2025-03-01", None)],
        );
        let due = next_due(&h, d("2026-12-19"), true, &[]).unwrap();
        assert_eq!(due.kind, Kind::Graduated);
        assert_eq!(due.occasion, d("2027-03-01"));
        assert_eq!(due.due, d("2027-02-01"));
        let (title, note) = describe(&due, "Anna Muster", "WE 1 · Haus A", &settings());
        assert_eq!(title, "Staffel-Erinnerung an Anna Muster: Stufe 03/2027");
        assert_eq!(
            note,
            "WE 1 · Haus A. Erinnerung an die Stufe ab 03/2027 bis 01.02.2027 beim Mieter. \
             Die Automatik erzeugt das Schreiben ab 31.12.2026."
        );
        // Schreiben zur Stufe erzeugt: nichts mehr offen
        let letters = [(Kind::Graduated, d("2027-03-01"))];
        assert_eq!(next_due(&h, d("2026-12-19"), true, &letters), None);
        // Nach der letzten Stufe: Vergleichsmiete, frühestens ein Jahr nach der Stufe
        let due = next_due(&h, d("2027-04-10"), true, &letters).unwrap();
        assert_eq!(due.kind, Kind::Comparable);
        assert_eq!(due.occasion, d("2027-03-01"));
        assert_eq!(due.due, d("2028-03-01"));
        assert_eq!(due.effective, d("2028-06-01"));
        assert_eq!(due.note, "nach der Staffel");
    }

    #[test]
    fn index_deadline_stays_while_unchanged() {
        let h = history(
            vec![
                amount("2024-05-01", 70_000, "contract"),
                amount("2025-08-01", 72_000, "index"),
            ],
            vec![term("index", "2024-05-01", None)],
        );
        // Ein Jahr unverändert ab 08/2026: Erklärung im Juni 2026 für 08/2026
        for today in ["2026-01-15", "2026-12-19"] {
            let due = next_due(&h, d(today), true, &[]).unwrap();
            assert_eq!(due.kind, Kind::Index);
            assert_eq!(due.occasion, d("2025-08-01"));
            assert_eq!(due.from, d("2026-06-01"));
            assert_eq!(due.due, d("2026-06-30"));
            assert_eq!(due.effective, d("2026-08-01"));
        }
        // Erklärung erzeugt, Sollmiete noch nicht hinterlegt
        assert_eq!(
            next_due(&h, d("2026-12-19"), true, &[(Kind::Index, d("2027-02-01"))]),
            None
        );
        // Ein älteres Schreiben zählt nicht
        assert!(next_due(&h, d("2026-12-19"), true, &[(Kind::Index, d("2025-08-01"))]).is_some());
    }

    #[test]
    fn comparable_only_for_flats() {
        let h = history(
            vec![
                amount("2023-04-01", 70_000, "contract"),
                amount("2025-02-01", 74_000, "comparable"),
                // Modernisierung zählt für die Sperrfrist nicht
                amount("2025-09-01", 79_000, "modernization"),
            ],
            Vec::new(),
        );
        let due = next_due(&h, d("2025-12-01"), true, &[]).unwrap();
        assert_eq!(due.kind, Kind::Comparable);
        assert_eq!(due.occasion, d("2025-02-01"));
        assert_eq!(due.due, d("2026-02-01"));
        assert_eq!(due.effective, d("2026-05-01"));
        let (title, note) = describe(&due, "Ben", "", &settings());
        assert_eq!(title, "Vergleichsmiete Ben prüfen");
        assert_eq!(
            note,
            "Kaltmiete unverändert seit 02/2025. Erhöhungsverlangen ab 01.02.2026 möglich, \
             wirksam frühestens ab 05/2026 (dritter Monat nach Zugang)."
        );
        assert_eq!(next_due(&h, d("2025-12-01"), false, &[]), None);
        assert_eq!(
            next_due(
                &h,
                d("2026-03-01"),
                true,
                &[(Kind::Comparable, d("2026-06-01"))]
            ),
            None
        );
        // Vereinbarte Erhöhung: nichts anstehend
        let mut agreed = h.clone();
        agreed
            .amounts
            .push(amount("2026-06-01", 82_000, "comparable"));
        assert_eq!(next_due(&agreed, d("2026-03-01"), true, &[]), None);
    }
}
