//! Schreiben, deren neue Miete nicht hinterlegt ist. Ein Schreiben hält das nächste nur so lange
//! auf, wie noch etwas aus ihm werden kann:
//!
//! - Indexanpassung, nicht verschickt: bis zum Ende des Monats, ab dem sie gelten sollte. Danach
//!   ist sie liegen geblieben und braucht eine neue Erklärung.
//! - Indexanpassung, verschickt: Sie gilt auch ohne Hinterlegen, die nächste folgt ein Jahr
//!   später (§ 557b Abs. 2 BGB). Bis dahin erinnert die Aufgabe ans Hinterlegen.
//! - Vergleichsmiete: bis zum Ende der Klagefrist. Der Mieter kann bis zum Ablauf des zweiten
//!   Monats nach dem Zugang zustimmen, danach bleiben drei Monate für eine Klage (§ 558b Abs. 2
//!   BGB). Dann braucht es ein neues Verlangen.
//! - Nicht weiterverfolgt: Die nächste Möglichkeit steht ein Jahr später an.
//!
//! Danach richten sich die Automatik (auto.rs) und die anstehenden Aufgaben (due.rs).

use tokio_postgres::GenericClient;

use crate::{date::Date, form::Kind, legal::History, web::AppError};

/// Was von einem Schreiben zählt
#[derive(Clone, Debug)]
pub struct Past {
    pub id: i32,
    pub contract: i32,
    pub kind: Kind,
    /// Neue Miete ab (Monat)
    pub effective: Date,
    pub new_base: i64,
    /// Beim Mieter spätestens am
    pub send_by: Option<Date>,
    /// Per Mail oder auf anderem Weg verschickt, zuerst am
    pub sent: Option<Date>,
    pub recorded: bool,
    pub dropped: bool,
}

impl Past {
    /// Monat des Zugangs: beim Versand, solange das Schreiben nicht raus ist, wie geplant. Kommt
    /// ein Brief erst im nächsten Monat an, sind die Fristen in Wahrheit länger, nie kürzer.
    fn receipt(&self) -> Date {
        self.sent
            .or(self.send_by)
            .unwrap_or_else(|| self.effective.add_months(-3))
            .first_of_month()
    }

    /// Vergleichsmiete: letzter Tag für die Zustimmung des Mieters
    pub fn consent_until(&self) -> Date {
        self.receipt().add_months(3).add_days(-1)
    }

    /// Vergleichsmiete: letzter Tag für eine Klage auf Zustimmung
    pub fn claim_until(&self) -> Date {
        self.receipt().add_months(6).add_days(-1)
    }
}

/// Schreiben aller oder eines Mietverhältnisses, nach Nummer
pub async fn load(db: &impl GenericClient, contract: Option<i32>) -> Result<Vec<Past>, AppError> {
    Ok(db
        .query(
            "SELECT id, contract_id, kind, to_char(effective_month, 'YYYY-MM-DD'),
                    round(new_base * 100)::bigint, to_char(send_by, 'YYYY-MM-DD'),
                    to_char(least((mailed_at AT TIME ZONE 'Europe/Berlin')::date, posted_on),
                            'YYYY-MM-DD'), recorded, dropped_at IS NOT NULL
             FROM rent_letters.letters WHERE $1::int IS NULL OR contract_id = $1 ORDER BY id",
            &[&contract],
        )
        .await?
        .iter()
        .filter_map(|row| {
            Some(Past {
                id: row.get(0),
                contract: row.get(1),
                kind: Kind::from_code(row.get(2))?,
                effective: Date::parse(row.get(3))?,
                new_base: row.get(4),
                send_by: row.get::<_, Option<&str>>(5).and_then(Date::parse),
                sent: row.get::<_, Option<&str>>(6).and_then(Date::parse),
                recorded: row.get(7),
                dropped: row.get(8),
            })
        })
        .collect())
}

/// Ob ein weiteres Schreiben derselben Art an der Reihe ist
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Zur jetzigen Miete gibt es noch kein Schreiben
    First,
    /// Das letzte Schreiben ist noch offen
    Waiting,
    /// Aus dem letzten Schreiben ist nichts geworden
    Again {
        /// Monat, ab dem es gelten sollte
        last: Date,
        /// Neue Miete durch das nächste frühestens ab
        from: Date,
    },
}

/// Stand der Schreiben einer Art (Index- oder Vergleichsmiete) eines Mietverhältnisses, dessen
/// Kaltmiete seit `since` unverändert ist. Es zählt das zuletzt angelegte.
pub fn next(letters: &[Past], kind: Kind, since: Date, today: Date) -> Next {
    let Some(letter) = letters
        .iter()
        .rfind(|letter| letter.kind == kind && letter.effective > since)
    else {
        return Next::First;
    };
    let last = letter.effective;
    if letter.dropped {
        return Next::Again {
            last,
            from: last.add_months(12),
        };
    }
    // `from` lässt Zeit für den Zugang: beim Index zwei, bei der Vergleichsmiete drei Monate
    let (end, from) = match kind {
        Kind::Index if letter.sent.is_some() || letter.recorded => {
            (last.add_months(10), last.add_months(12))
        }
        Kind::Index => (last.add_months(1), last.add_months(3)),
        _ => {
            let end = open_until(letter);
            (end, end.add_months(3))
        }
    };
    if today < end {
        Next::Waiting
    } else {
        Next::Again { last, from }
    }
}

/// Schreiben eines Mietverhältnisses, deren neue Miete jetzt zu hinterlegen ist: verschickt oder
/// ihre Frist zum Verschicken ist vorbei. Je Art nur das zuletzt angelegte, und nur, solange die
/// Eingangskontrolle keine spätere Änderung kennt.
pub fn to_record<'a>(letters: &'a [Past], history: &History, today: Date) -> Vec<&'a Past> {
    letters
        .iter()
        .enumerate()
        .filter(|(index, letter)| {
            let newer = letters[index + 1..]
                .iter()
                .any(|other| other.kind == letter.kind);
            letter.kind.records()
                && !letter.recorded
                && !letter.dropped
                && !newer
                && started(letter, today)
                && today < open_until(letter)
                && !changed_from(history, letter.effective)
        })
        .map(|(_, letter)| letter)
        .collect()
}

/// Verschickt, oder es müsste schon beim Mieter sein. Vereinbarungen haben keine Frist, sie
/// werden oft bei einem Treffen unterschrieben. Bei der Vergleichsmiete läuft ohne Versand keine
/// Frist für die Zustimmung; erst wenn auch sie vorbei wäre, wurde wohl nur der Vermerk vergessen.
fn started(letter: &Past, today: Date) -> bool {
    let overdue = match letter.kind {
        Kind::Comparable => letter.consent_until(),
        _ => letter
            .send_by
            .unwrap_or_else(|| letter.effective.add_months(-1)),
    };
    letter.sent.is_some() || today > overdue
}

/// Erster Tag, an dem aus dem Schreiben nichts mehr wird
fn open_until(letter: &Past) -> Date {
    match letter.kind {
        Kind::Index if letter.sent.is_none() => letter.effective.add_months(1),
        Kind::Comparable => letter.claim_until().add_days(1),
        _ => letter.effective.add_months(12),
    }
}

/// Ab dem Monat ist eine andere Kaltmiete oder Vertragsart hinterlegt, etwa von Hand
fn changed_from(history: &History, month: Date) -> bool {
    history.terms.iter().any(|term| term.from >= month)
        || history
            .amounts
            .windows(2)
            .any(|pair| pair[1].from >= month && pair[1].base != pair[0].base)
}
