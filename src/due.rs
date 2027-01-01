//! Anstehende Mietanpassungen je Mietverhältnis für den Aufgaben-Service (tasks): die Erinnerung
//! an die nächste Stufe einer Staffelmiete, die nächste Anpassung einer Indexmiete und bei
//! Wohnungen die Prüfung einer Erhöhung bis zur ortsüblichen Vergleichsmiete. Die Fristen kommen
//! aus legal.rs, so wie für die Übersicht und die Automatik.
//!
//! Steht in rent_letters.due, eine Zeile je Mietverhältnis, Art und Anlass. Der Anlass bleibt
//! gleich, bis die Miete sich ändert (Monat der Stufe, bei Index- und Vergleichsmiete der Monat,
//! seit dem die Kaltmiete unverändert ist), damit tasks eine erledigte Aufgabe nicht neu anlegt.
//! Ist das passende Schreiben erzeugt, fällt die Zeile weg. Wird daraus nichts, kommt sie mit
//! einem neuen Anlass wieder (pending.rs). Die Prüfung der Vergleichsmiete legt tasks ein Jahr
//! nach dem Abhaken wieder vor (repeat_months).
//!
//! Dazu die Erinnerung, die neue Miete eines Schreibens zu hinterlegen (Art `record`, eine Zeile
//! je Schreiben). Sie steht, bis die Miete hinterlegt oder das Schreiben aufgegeben ist, und
//! kommt nach dem Abhaken jeden Monat wieder. Bei der Vergleichsmiete steht sie bis zum Ende der
//! Frist für die Zustimmung, danach folgt bis zum Ende der Klagefrist die Art `claim`.
//!
//! Neu berechnet beim Start, alle zehn Minuten und nach jeder Änderung an einem Schreiben.

use std::time::Duration;

use common::due::Row;

use crate::{
    auto::{self, Settings},
    contract::{self, Active},
    date::Date,
    form::Kind,
    format::euro,
    legal::{self, History},
    pending::{self, Next, Past},
    web::{AppError, Shared},
};

/// Ist eine Erhöhung bis zur Vergleichsmiete geprüft, aber nicht verlangt, steht die nächste
/// Prüfung nach einem Jahr an.
const REVIEW_MONTHS: i32 = 12;

/// Art der Erinnerung ans Hinterlegen in rent_letters.due
const RECORD: &str = "record";
/// Klagefrist nach einem Verlangen zur Vergleichsmiete ohne Zustimmung
const CLAIM: &str = "claim";

/// Was bei einem Mietverhältnis als Nächstes ansteht
#[derive(Debug, PartialEq, Eq)]
pub struct Due {
    pub kind: Kind,
    /// Anlass: Monat der Stufe, sonst Monat, seit dem die Kaltmiete unverändert ist
    pub occasion: Date,
    /// Fällig am: Staffel: Erinnerung beim Mieter einen Monat vor der Stufe (wie `send_by`
    /// der Schreiben), Index: letzter Tag für den Zugang zur frühestmöglichen Anpassung,
    /// Vergleichsmiete: erster Tag, an dem das Verlangen zugehen darf, nach den Sperrfristen
    /// und der Kappungsgrenze
    pub due: Date,
    /// Zugang frühestens ab
    pub from: Date,
    /// Neue Miete frühestens ab (Monat)
    pub effective: Date,
    /// Zusatz wie „nach der Staffel“
    pub note: String,
    /// Vergleichsmiete: Kappungsgrenze in Prozent, wenn sie vorher keine Erhöhung zulässt
    pub capped: Option<i64>,
    /// Monat eines früheren Schreibens zur selben Miete, aus dem nichts geworden ist
    pub failed: Option<Date>,
}

impl Due {
    /// Anlass in rent_letters.due: „2025-08“, nach einem erfolglosen Schreiben zum Februar 2027
    /// „2025-08/2027-02“. Das ist für tasks ein neuer Anlass, denn die Aufgabe zum ersten
    /// Schreiben ist erledigt. Ebenso, wenn erst die Kappungsgrenze den Termin bestimmt:
    /// „2025-08/kappung-2027-05“. Sonst fehlte die Aufgabe, falls eine zum früheren Termin nach
    /// den Sperrfristen schon abgehakt ist.
    fn key(&self) -> String {
        let mut key = self.occasion.iso_month();
        if let Some(month) = self.failed {
            key.push_str(&format!("/{}", month.iso_month()));
        }
        if self.capped.is_some() {
            key.push_str(&format!("/kappung-{}", self.effective.iso_month()));
        }
        key
    }
}

/// Das Nächste, was bei einem Mietverhältnis ansteht, nichts nach dem letzten Monat. `letters`:
/// Schreiben zu diesem Mietverhältnis. `residential`: Wohnung, nur dort gilt § 558 BGB.
pub fn next_due(
    history: &History,
    today: Date,
    residential: bool,
    letters: &[Past],
) -> Option<Due> {
    next(history, today, residential, letters)
        .filter(|due| history.end.is_none_or(|end| due.effective <= end))
}

fn next(history: &History, today: Date, residential: bool, letters: &[Past]) -> Option<Due> {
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
                .any(|letter| letter.kind == Kind::Graduated && letter.effective == step);
            return (!written).then(|| Due {
                kind: Kind::Graduated,
                occasion: step,
                due: step.add_months(-1),
                from: step.add_months(-1),
                effective: step,
                note: String::new(),
                capped: None,
                failed: None,
            });
        }
    }
    let possibility = history.next_possible(today)?;
    let indexed = possibility.kind == "index";
    let kind = if indexed {
        Kind::Index
    } else {
        Kind::Comparable
    };
    let (failed, earliest) = match pending::next(letters, kind, possibility.since, today) {
        Next::First => (None, possibility.since),
        Next::Waiting => return None,
        Next::Again { last, from } => (Some(last), from),
    };
    if indexed {
        // Frühestmögliche Anpassung ein Jahr nach der letzten Änderung, bei einer erst später
        // beginnenden Indexmiete ab deren Beginn. Anders als `possibility.effective` nicht vom
        // heutigen Tag abhängig, damit der Termin stehen bleibt, auch wenn er verstrichen ist.
        let start = history
            .terms
            .iter()
            .find(|term| term.from > today.first_of_month())
            .map_or(possibility.since, |term| term.from);
        let effective = possibility.since.add_months(12).max(start).max(earliest);
        let from = effective.add_months(-2);
        return Some(Due {
            kind,
            occasion: possibility.since,
            due: from.last_of_month(),
            from,
            effective,
            note: possibility.note,
            capped: None,
            failed,
        });
    }
    if !residential {
        return None;
    }
    let send = possibility.send.max(earliest.add_months(-3));
    Some(Due {
        kind,
        occasion: possibility.since,
        due: send,
        from: send,
        effective: legal::comparable_effective(send).max(possibility.since.add_months(15)),
        note: possibility.note,
        capped: (possibility.capped && send == possibility.send).then_some(history.cap),
        failed,
    })
}

/// Einheit und Objekt als erster Satz der Notiz
fn place_sentence(place: &str) -> String {
    if place.is_empty() {
        String::new()
    } else {
        format!("{place}. ")
    }
}

/// Titel und Notiz der Aufgabe
pub fn describe(due: &Due, tenant: &str, place: &str, settings: &Settings) -> (String, String) {
    let place = place_sentence(place);
    let failed = due.failed.map_or(String::new(), |month| {
        format!(
            " Das Schreiben zum {} ist nicht hinterlegt.",
            month.short_month()
        )
    });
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
            note.push_str(&failed);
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
            let capped = due.capped.map_or(String::new(), |percent| {
                format!(
                    " Vorher ist die Kappungsgrenze von {percent} % in drei Jahren ausgeschöpft."
                )
            });
            (
                format!("Vergleichsmiete {tenant} prüfen"),
                format!(
                    "{place}Kaltmiete unverändert seit {}{after}. Erhöhungsverlangen ab {} \
                     möglich, wirksam frühestens ab {} (dritter Monat nach Zugang).{capped}{failed}",
                    due.occasion.short_month(),
                    due.from,
                    due.effective.short_month()
                ),
            )
        }
    }
}

/// Titel und Notiz der Erinnerung, die Miete eines Schreibens zu hinterlegen
fn describe_record(letter: &Past, tenant: &str, place: &str) -> (String, String) {
    let place = place_sentence(place);
    let month = letter.effective.short_month();
    let rent = euro(letter.new_base);
    let unsent = if letter.sent.is_some() {
        ""
    } else {
        " Als verschickt ist das Schreiben nicht vermerkt."
    };
    let give_up = "Wird nichts daraus: auf der Seite des Schreibens „Nicht weiterverfolgen“.";
    match letter.kind {
        Kind::Comparable => {
            // Später verschickt als geplant: dritter Monat nach dem Zugang (§ 558b Abs. 1 BGB)
            let late = letter
                .sent
                .map(legal::comparable_effective)
                .filter(|month| *month > letter.effective)
                .map_or_else(String::new, |month| {
                    format!(
                        " Durch den späteren Versand gilt sie erst ab {}.",
                        month.short_month()
                    )
                });
            (
                format!("Zustimmung {tenant} zur Mieterhöhung ab {month}"),
                format!(
                    "{place}Mit der Zustimmung {rent} kalt ab {month} hinterlegen.{late} Die \
                     Frist dafür endet am {}, danach bleiben drei Monate für eine Klage (§ 558b \
                     Abs. 2 BGB). {give_up}",
                    letter.consent_until()
                ),
            )
        }
        kind if kind.is_agreement() => (
            format!("Unterschriebene Vereinbarung {tenant} hinterlegen"),
            format!("{place}{} ab {month}. {give_up}{unsent}", kind.label()),
        ),
        _ => (
            format!("Neue Miete {tenant} ab {month} hinterlegen"),
            format!(
                "{place}{rent} kalt ab {month} steht noch nicht in der Eingangskontrolle, sie \
                 rechnet weiter mit der bisherigen Miete. {give_up}{unsent}"
            ),
        ),
    }
}

/// Titel und Notiz zur Klagefrist
fn describe_claim(letter: &Past, tenant: &str, place: &str) -> (String, String) {
    let place = place_sentence(place);
    let month = letter.effective.short_month();
    let unsent = if letter.sent.is_some() {
        ""
    } else {
        " Als verschickt ist das Schreiben nicht vermerkt, gerechnet ist mit dem geplanten Zugang."
    };
    (
        format!("Klagefrist {tenant}: Mieterhöhung ab {month}"),
        format!(
            "{place}Die Frist für die Zustimmung ist am {} abgelaufen. Hat der Mieter zugestimmt, \
             {} kalt hinterlegen. Sonst lässt sich die Zustimmung bis {} einklagen (§ 558b Abs. 2 \
             BGB), danach braucht es ein neues Verlangen. Soll es dabei bleiben: auf der Seite \
             des Schreibens „Nicht weiterverfolgen“.{unsent}",
            letter.consent_until(),
            euro(letter.new_base),
            letter.claim_until()
        ),
    )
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
    let db = state.db().await?;
    // Ohne Leserecht auf die Mietverhältnisse bleibt der letzte Stand stehen
    let Some(active) = contract::active(&**db).await? else {
        return Ok(());
    };
    let settings = auto::settings(&**db).await?;
    let today = contract::today(&**db).await?;
    let letters = pending::load(&**db, None).await?;
    let rows: Vec<Row> = active
        .iter()
        .flat_map(|item| rows(item, &letters, today, &settings))
        .collect();
    common::due::replace(&**db, "rent_letters", &rows).await
}

/// Was bei einem Mietverhältnis ansteht: die nächste Anpassung und Mieten zum Hinterlegen
fn rows(item: &Active, letters: &[Past], today: Date, settings: &Settings) -> Vec<Row> {
    let own: Vec<Past> = letters
        .iter()
        .filter(|letter| letter.contract == item.id)
        .cloned()
        .collect();
    // Ohne verknüpfte Einheit wie eine Wohnung behandeln, die Übersicht tut das auch
    let residential = matches!(item.unit_kind.as_str(), "apartment" | "");
    let place = [item.unit.as_str(), item.property.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let contract = ("Mietverhältnis", format!("/eingang/vertraege/{}", item.id));
    let adjustment = next_due(&item.history, today, residential, &own).map(|due| {
        let (title, note) = describe(&due, &item.tenant, &place, settings);
        let create = format!(
            "/objekte/schreiben/neu?vertrag={}&art={}",
            item.id,
            due.kind.slug()
        );
        Row {
            kind: due.kind.code(),
            repeat: (due.kind == Kind::Comparable).then_some(REVIEW_MONTHS),
            reference: item.id,
            occasion: due.key(),
            title,
            note,
            due: due.due,
            links: vec![("Schreiben erstellen", create), contract.clone()],
        }
    });
    let to_record = pending::to_record(&own, &item.history, today);
    let ends = |month: Date| item.history.end.is_some_and(|end| month > end);
    let to_record = to_record
        .into_iter()
        .filter(|letter| !ends(letter.effective));
    let to_record = to_record.map(|letter| {
        let comparable = letter.kind == Kind::Comparable;
        let claim = comparable && today > letter.consent_until();
        let (title, note) = if claim {
            describe_claim(letter, &item.tenant, &place)
        } else {
            describe_record(letter, &item.tenant, &place)
        };
        Row {
            kind: if claim { CLAIM } else { RECORD },
            repeat: (!claim).then_some(1),
            reference: letter.id,
            occasion: letter.effective.iso_month(),
            title,
            note,
            due: if claim {
                letter.claim_until()
            } else if comparable {
                letter.consent_until()
            } else {
                letter.effective.add_days(-1)
            },
            links: vec![
                ("Schreiben", format!("/objekte/schreiben/{}", letter.id)),
                contract.clone(),
            ],
        }
    });
    adjustment.into_iter().chain(to_record).collect()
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
            cap: legal::CAP,
        }
    }

    fn letter(kind: Kind, effective: &str) -> Past {
        Past {
            id: 1,
            contract: 1,
            kind,
            effective: d(effective),
            new_base: 81_230,
            send_by: Some(match kind {
                Kind::Comparable => d(effective).add_days(-1).add_months(-2).last_of_month(),
                _ => d(effective).add_months(-2).last_of_month(),
            }),
            sent: None,
            recorded: false,
            dropped: false,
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
    fn nothing_after_the_last_month() {
        let mut h = history(
            vec![
                amount("2025-03-01", 80_000, "contract"),
                amount("2027-03-01", 82_000, "graduated"),
            ],
            Vec::new(),
        );
        let step = |h: &History| next_due(h, d("2026-12-19"), true, &[]).map(|due| due.effective);
        h.end = Some(d("2027-03-01"));
        assert_eq!(step(&h), Some(d("2027-03-01")));
        h.end = Some(d("2027-02-01"));
        assert_eq!(step(&h), None);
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
        let letters = [letter(Kind::Graduated, "2027-03-01")];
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
            next_due(
                &h,
                d("2026-12-19"),
                true,
                &[letter(Kind::Index, "2027-02-01")]
            ),
            None
        );
        // Ein älteres Schreiben zählt nicht
        let old = [letter(Kind::Index, "2025-08-01")];
        assert_eq!(
            next_due(&h, d("2026-12-19"), true, &old).unwrap().key(),
            "2025-08"
        );
    }

    #[test]
    fn a_letter_without_result_does_not_block_the_next_index_adjustment() {
        let h = history(
            vec![
                amount("2024-05-01", 70_000, "contract"),
                amount("2025-08-01", 72_000, "index"),
            ],
            vec![term("index", "2024-05-01", None)],
        );
        let next = |letter: &Past, today: &str| {
            next_due(&h, d(today), true, std::slice::from_ref(letter))
                .map(|due| (due.key(), due.due.iso(), due.effective.iso()))
        };
        let again = |due: &str, effective: &str| {
            Some(("2025-08/2026-10".into(), due.into(), effective.into()))
        };
        // Nicht verschickt: Mit dem Ablauf des Monats braucht es eine neue Erklärung
        let mut letter = letter(Kind::Index, "2026-10-01");
        assert_eq!(next(&letter, "2026-10-31"), None);
        assert_eq!(
            next(&letter, "2026-11-01"),
            again("2026-11-30", "2027-01-01")
        );
        // Verschickt: gilt, die nächste Anpassung ein Jahr später
        letter.sent = Some(d("2026-08-10"));
        assert_eq!(next(&letter, "2027-07-31"), None);
        let regular = again("2027-08-31", "2027-10-01");
        assert_eq!(next(&letter, "2027-08-01"), regular);
        // Nicht weiterverfolgt: gleicher Termin, steht sofort an
        letter.dropped = true;
        assert_eq!(next(&letter, "2026-10-05"), regular);

        // Ein neues Schreiben zählt statt des alten
        let mut second = letter.clone();
        second.dropped = false;
        second.effective = d("2027-10-01");
        let both = [letter, second];
        assert_eq!(next_due(&h, d("2027-08-10"), true, &both), None);
        let due = next_due(&h, d("2027-08-10"), true, &both[..1]).unwrap();
        let (_, note) = describe(&due, "Anna", "", &settings());
        assert!(
            note.ends_with("Das Schreiben zum 10/2026 ist nicht hinterlegt."),
            "{note}"
        );
    }

    #[test]
    fn reminds_to_record_the_new_rent() {
        let mut h = history(vec![amount("2025-08-01", 72_000, "contract")], Vec::new());
        let open = |h: &History, letters: &[Past], today: &str| -> Vec<i32> {
            let found = pending::to_record(letters, h, d(today));
            found.iter().map(|letter| letter.id).collect()
        };
        let mut index = letter(Kind::Index, "2026-10-01");
        // Zugang bis Ende August: bis dahin steht das Verschicken an
        assert!(open(&h, std::slice::from_ref(&index), "2026-08-31").is_empty());
        assert_eq!(
            open(&h, std::slice::from_ref(&index), "2026-09-01"),
            [index.id]
        );
        index.sent = Some(d("2026-08-10"));
        assert_eq!(
            open(&h, std::slice::from_ref(&index), "2026-08-10"),
            [index.id]
        );
        let (title, note) = describe_record(&index, "Anna", "WE 1");
        assert_eq!(title, "Neue Miete Anna ab 10/2026 hinterlegen");
        assert!(
            note.starts_with(&format!("WE 1. {} kalt ab 10/2026", euro(81_230))),
            "{note}"
        );

        // Je Art nur das neueste, ohne freie Schreiben und Staffel-Erinnerungen
        let mut comparable = letter(Kind::Comparable, "2026-11-01");
        comparable.id = 2;
        comparable.sent = Some(d("2026-08-20"));
        let mut newer = index.clone();
        newer.id = 3;
        let mut reminder = letter(Kind::Graduated, "2026-10-01");
        reminder.sent = Some(d("2026-08-20"));
        let letters = [index.clone(), comparable.clone(), newer, reminder];
        assert_eq!(open(&h, &letters, "2026-09-10"), [2, 3]);
        let (title, note) = describe_record(&comparable, "Ben", "");
        assert_eq!(title, "Zustimmung Ben zur Mieterhöhung ab 11/2026");
        assert!(note.contains("endet am 31.10.2026"), "{note}");

        for change in [
            |letter: &mut Past| letter.recorded = true,
            |letter: &mut Past| letter.dropped = true,
        ] {
            let mut done = index.clone();
            change(&mut done);
            assert!(open(&h, &[done], "2026-09-10").is_empty());
        }
        // Von Hand in der Eingangskontrolle eingetragen
        h.amounts.push(amount("2026-10-01", 81_230, "index"));
        assert!(open(&h, &[index], "2026-09-10").is_empty());
    }

    /// § 558b Abs. 2 BGB: Zustimmung bis Ende des zweiten Monats nach dem Zugang, dann drei
    /// Monate für die Klage
    #[test]
    fn consent_and_claim_count_from_the_day_it_was_sent() {
        let h = history(vec![amount("2025-01-01", 72_000, "contract")], Vec::new());
        let item = |letter: &Past, today: &str| {
            let active = Active {
                id: 1,
                tenant: "Ben".into(),
                unit: String::new(),
                property: String::new(),
                base_rent: 72_000,
                since: String::new(),
                next: String::new(),
                kind: "standard".into(),
                term: String::new(),
                possible: String::new(),
                unit_kind: "apartment".into(),
                history: h.clone(),
            };
            rows(&active, std::slice::from_ref(letter), d(today), &settings())
                .into_iter()
                .map(|row| (row.kind, row.due.iso(), row.note))
                .find(|(kind, _, _)| [RECORD, CLAIM].contains(kind))
        };
        let step = |letter: &Past, today: &str| item(letter, today).map(|(k, due, _)| (k, due));
        let expect = |kind, due: &str| Some((kind, due.to_owned()));
        // Zugang im Januar geplant, neue Miete ab April
        let mut letter = letter(Kind::Comparable, "2027-04-01");
        assert_eq!(letter.send_by, Some(d("2027-01-31")));
        assert_eq!(step(&letter, "2027-02-10"), None, "erst verschicken");
        assert_eq!(step(&letter, "2027-04-01"), expect(CLAIM, "2027-06-30"));
        letter.sent = Some(d("2027-01-20"));
        assert_eq!(step(&letter, "2027-01-20"), expect(RECORD, "2027-03-31"));
        assert_eq!(step(&letter, "2027-03-31"), expect(RECORD, "2027-03-31"));
        assert_eq!(step(&letter, "2027-04-01"), expect(CLAIM, "2027-06-30"));
        assert_eq!(step(&letter, "2027-06-30"), expect(CLAIM, "2027-06-30"));
        assert_eq!(step(&letter, "2027-07-01"), None);
        // Früher verschickt: die Fristen enden früher
        letter.sent = Some(d("2026-12-20"));
        assert_eq!(step(&letter, "2027-03-01"), expect(CLAIM, "2027-05-31"));
        // Später verschickt: sie enden später, und die neue Miete beginnt später
        letter.sent = Some(d("2027-02-02"));
        let (kind, due, note) = item(&letter, "2027-04-15").unwrap();
        assert_eq!((kind, due.as_str()), (RECORD, "2027-04-30"));
        assert!(note.contains("gilt sie erst ab 05/2027"), "{note}");
        letter.recorded = true;
        assert_eq!(step(&letter, "2027-04-15"), None);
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
                &[letter(Kind::Comparable, "2026-06-01")]
            ),
            None
        );
        // Ohne Zustimmung und ohne Klage: nach drei Monaten braucht es ein neues Verlangen
        let mut refused = letter(Kind::Comparable, "2026-06-01");
        let next = |letter: &Past, today: &str| {
            let due = next_due(&h, d(today), true, std::slice::from_ref(letter))?;
            Some((due.key(), due.due.iso(), due.effective.iso()))
        };
        assert_eq!(next(&refused, "2026-08-31"), None);
        assert_eq!(
            next(&refused, "2026-09-01"),
            Some((
                "2025-02/2026-06".into(),
                "2026-09-01".into(),
                "2026-12-01".into()
            ))
        );
        // Abgelehnt und abgehakt: Prüfung ein Jahr nach dem Verlangen
        refused.dropped = true;
        assert_eq!(
            next(&refused, "2026-05-10"),
            Some((
                "2025-02/2026-06".into(),
                "2027-03-01".into(),
                "2027-06-01".into()
            ))
        );
        // Nach Sperrfrist ab 02/2026, die Kappungsgrenze lässt erst ab 11/2026 mehr zu
        let mut capped = h.clone();
        capped.amounts = vec![
            amount("2020-01-01", 60_000, "contract"),
            amount("2023-11-01", 66_000, "comparable"),
            amount("2025-02-01", 72_000, "comparable"),
        ];
        let due = next_due(&capped, d("2025-12-01"), true, &[]).unwrap();
        assert_eq!(due.key(), "2025-02/kappung-2026-11");
        assert_eq!((due.due, due.effective), (d("2026-08-01"), d("2026-11-01")));
        let (_, note) = describe(&due, "Ben", "", &settings());
        assert!(
            note.ends_with("Vorher ist die Kappungsgrenze von 20 % in drei Jahren ausgeschöpft."),
            "{note}"
        );
        // Derselbe Anlass, auch wenn der Termin verstrichen ist
        let later = next_due(&capped, d("2027-03-10"), true, &[]).unwrap();
        assert_eq!((later.key(), later.due), (due.key(), due.due));
        // Nach einem erfolglosen Verlangen bestimmt dessen Frist den Termin
        let late = next_due(
            &capped,
            d("2027-07-10"),
            true,
            &[letter(Kind::Comparable, "2027-01-01")],
        );
        assert_eq!(late.unwrap().key(), "2025-02/2027-01");
        // Vereinbarte Erhöhung: nichts anstehend
        let mut agreed = h.clone();
        agreed
            .amounts
            .push(amount("2026-06-01", 82_000, "comparable"));
        assert_eq!(next_due(&agreed, d("2026-03-01"), true, &[]), None);
    }
}
