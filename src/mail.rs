//! Versand der Schreiben per Mail über den Service mail. rent-letters legt die Nachricht mit
//! dem PDF als Anhang in `mail.messages` an (Rolle `mail_client`, Verweis `letter:<id>`), mail
//! verschickt sie über SMTP. Der Stand kommt aus `mail.messages`. Verschickte Mails stehen
//! zusätzlich in `rent_letters.letters` (`mailed_at`, `mailed_to`), damit tasks die Aufgabe zum
//! Verschicken erledigen kann. Abgeglichen wird bei jeder Seite und jede Minute.

use std::{collections::HashMap, time::Duration};

use tokio_postgres::GenericClient;

use crate::{
    contract::Sender,
    form::Kind,
    pages::Letter,
    web::{AppError, Shared},
};

pub const NO_MAIL: &str = "Der Mailversand ist noch nicht eingerichtet (Rolle mail_client). \
    Den Stack in Portainer aktualisieren, damit db-init sie vergibt.";

pub const NOT_CONFIGURED: &str = "Im Postfach ist noch kein Konto eingerichtet (MAIL_USER im \
    Service mail). Mails bleiben bis dahin im Postausgang.";

/// Darf der eigene User über mail verschicken?
pub enum Access {
    /// Ja; `configured`: im Service mail ist ein Postfach eingerichtet
    Ready { configured: bool },
    /// Rolle mail_client fehlt oder mail läuft noch nicht
    Missing,
}

pub async fn access(db: &impl GenericClient) -> Result<Access, AppError> {
    // CASE statt AND: Ohne USAGE auf das Schema scheitert schon to_regclass, ohne Tabelle
    // has_table_privilege
    let ready: bool = db
        .query_one(
            "SELECT CASE WHEN NOT EXISTS (SELECT FROM pg_namespace WHERE nspname = 'mail')
                           THEN false
                         WHEN NOT has_schema_privilege('mail', 'USAGE') THEN false
                         WHEN to_regclass('mail.message_attachments') IS NULL
                           OR to_regclass('mail.status') IS NULL THEN false
                         ELSE has_table_privilege('mail.messages', 'SELECT')
                              AND has_column_privilege('mail.messages', 'subject', 'INSERT')
                              AND has_column_privilege('mail.message_attachments', 'data', 'INSERT')
                              AND has_table_privilege('mail.status', 'SELECT')
                    END",
            &[],
        )
        .await?
        .get(0);
    if !ready {
        return Ok(Access::Missing);
    }
    let configured = db
        .query_opt("SELECT configured FROM mail.status", &[])
        .await?
        .is_some_and(|row| row.get(0));
    Ok(Access::Ready { configured })
}

/// Eine Nachricht zu einem Schreiben
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: i32,
    pub letter: i32,
    /// queued, sent, failed
    pub status: String,
    pub to: String,
    pub error: String,
    pub attempts: i16,
    /// Tag des Versands, TT.MM.JJJJ
    pub sent_on: String,
    /// Zeitpunkt des Versands, TT.MM.JJJJ HH:MM
    pub sent_at: String,
    /// Angelegt, TT.MM.JJJJ HH:MM
    pub created: String,
}

/// Stand des Mailversands eines Schreibens
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Tag des letzten Versands, TT.MM.JJJJ; leer = noch nie verschickt
    pub sent_on: String,
    /// Adressen, an die an diesem Tag verschickt wurde
    pub sent_to: String,
    /// Wartende Nachrichten
    pub pending: Vec<Message>,
    /// Endgültig fehlgeschlagene Nachrichten nach dem letzten Versand
    pub failed: Vec<Message>,
    /// Alle Nachrichten, neueste zuerst
    pub history: Vec<Message>,
}

impl Summary {
    pub fn is_sent(&self) -> bool {
        !self.sent_on.is_empty()
    }

    /// „per Mail verschickt am 19.12.2026 an anna@example.org“
    pub fn sent_text(&self) -> String {
        if self.is_sent() {
            format!(
                "per Mail verschickt am {} an {}",
                self.sent_on, self.sent_to
            )
        } else {
            String::new()
        }
    }
}

/// Fasst die Nachrichten (nach id aufsteigend) je Schreiben zusammen
pub fn summarize(messages: Vec<Message>) -> HashMap<i32, Summary> {
    let mut summaries: HashMap<i32, Summary> = HashMap::new();
    for message in messages {
        let summary = summaries.entry(message.letter).or_default();
        match message.status.as_str() {
            "sent" => {
                if summary.sent_on != message.sent_on {
                    summary.sent_on = message.sent_on.clone();
                    summary.sent_to.clear();
                }
                if !summary
                    .sent_to
                    .split(", ")
                    .any(|to| to.eq_ignore_ascii_case(&message.to))
                {
                    if !summary.sent_to.is_empty() {
                        summary.sent_to.push_str(", ");
                    }
                    summary.sent_to.push_str(&message.to);
                }
                // Ein späterer Versand an dieselbe Adresse hebt den Fehler auf
                summary
                    .failed
                    .retain(|failed| !failed.to.eq_ignore_ascii_case(&message.to));
            }
            "queued" => summary.pending.push(message.clone()),
            "failed" => summary.failed.push(message.clone()),
            _ => {}
        }
        summary.history.insert(0, message);
    }
    summaries
}

/// Nachrichten zu einem oder allen Schreiben, ohne verworfene
pub async fn messages(
    db: &impl GenericClient,
    letter: Option<i32>,
) -> Result<Vec<Message>, AppError> {
    let reference = letter.map(|id| format!("letter:{id}"));
    let rows = db
        .query(
            "SELECT id, substr(reference, 8)::int, status, to_address, error, attempts,
                    coalesce(to_char(sent_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY'), ''),
                    coalesce(to_char(sent_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY HH24:MI'), ''),
                    to_char(created_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY HH24:MI')
             FROM mail.messages
             WHERE reference ~ '^letter:[0-9]{1,9}$' AND status <> 'cancelled'
               AND ($1::text IS NULL OR reference = $1)
             ORDER BY id",
            &[&reference],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|row| Message {
            id: row.get(0),
            letter: row.get(1),
            status: row.get(2),
            to: row.get(3),
            error: row.get(4),
            attempts: row.get(5),
            sent_on: row.get(6),
            sent_at: row.get(7),
            created: row.get(8),
        })
        .collect())
}

/// Stand je Schreiben. Ohne Rolle mail_client leer, die Seiten zeigen dann den Stand aus
/// `rent_letters.letters`.
pub async fn summaries(
    db: &impl GenericClient,
    letter: Option<i32>,
) -> Result<HashMap<i32, Summary>, AppError> {
    if matches!(access(db).await?, Access::Missing) {
        return Ok(HashMap::new());
    }
    let summaries = summarize(messages(db, letter).await?);
    store(db, letter, &summaries).await?;
    Ok(summaries)
}

/// Überträgt den letzten Versand nach `rent_letters.letters`
async fn store(
    db: &impl GenericClient,
    letter: Option<i32>,
    summaries: &HashMap<i32, Summary>,
) -> Result<(), AppError> {
    let mut ids = Vec::new();
    let mut addresses = Vec::new();
    for (id, summary) in summaries {
        if summary.is_sent() {
            ids.push(*id);
            addresses.push(summary.sent_to.clone());
        }
    }
    // Zeitpunkt des letzten Versands aus mail.messages
    db.execute(
        "UPDATE rent_letters.letters l
         SET mailed_at = s.sent_at, mailed_to = s.addresses
         FROM (SELECT u.id, u.addresses,
                      (SELECT max(m.sent_at) FROM mail.messages m
                       WHERE m.reference = 'letter:' || u.id AND m.status = 'sent') AS sent_at
               FROM unnest($1::int[], $2::text[]) AS u(id, addresses)) s
         WHERE l.id = s.id AND ($3::int IS NULL OR l.id = $3)
           AND (l.mailed_at IS DISTINCT FROM s.sent_at OR l.mailed_to <> s.addresses)",
        &[&ids, &addresses, &letter],
    )
    .await?;
    Ok(())
}

/// Gleicht jede Minute ab, damit tasks die Aufgabe zum Verschicken bald erledigt
pub fn spawn(state: Shared) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let result = async {
                let db = state.db().await?;
                summaries(&**db, None).await.map(|_| ())
            }
            .await;
            if let Err(error) = result {
                eprintln!("Abgleich des Mailversands: {error}");
            }
        }
    });
}

/// Formular „Per Mail senden“
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct MailForm {
    pub an: String,
    pub betreff: String,
    pub text: String,
}

/// Vorbelegung: Empfänger, Betreff und Begleittext
pub fn draft(letter: &Letter, sender: &Sender, to: &[String]) -> MailForm {
    let english = letter.inputs.language() == "en";
    let date = if english {
        letter.date.long_en()
    } else {
        letter.date.to_string()
    };
    let subject = match letter.kind {
        Kind::Free if !letter.inputs.betreff.trim().is_empty() => {
            letter.inputs.betreff.trim().to_owned()
        }
        kind if english => format!("{}, {date}", title(kind, true)),
        kind => format!("{} vom {date}", title(kind, false)),
    };
    let greeting = letter.inputs.anrede.trim();
    let greeting = if greeting.is_empty() {
        if english {
            "Dear Sir or Madam,"
        } else {
            "Sehr geehrte Damen und Herren,"
        }
    } else {
        greeting
    };
    let signature = if sender.signature.trim().is_empty() {
        sender.name.trim()
    } else {
        sender.signature.trim()
    };
    let plural = sender.plural;
    let mut body = format!("{greeting}\n\n");
    if english {
        body.push_str(&format!(
            "please find attached {} letter of {date} as a PDF.",
            if plural { "our" } else { "my" }
        ));
        if letter.kind.is_agreement() {
            body.push_str(&format!(
                " Please sign the agreement and return a signed copy to {}.",
                if plural { "us" } else { "me" }
            ));
        }
        body.push_str("\n\nYours sincerely\n");
    } else {
        body.push_str(&format!(
            "anbei erhalten Sie {} Schreiben vom {date} als PDF.",
            if plural { "unser" } else { "mein" }
        ));
        if letter.kind.is_agreement() {
            body.push_str(&format!(
                " Bitte unterschreiben Sie die Vereinbarung und senden Sie {} ein unterschriebenes Exemplar zurück.",
                if plural { "uns" } else { "mir" }
            ));
        }
        body.push_str("\n\nMit freundlichen Grüßen\n");
    }
    body.push_str(signature);
    MailForm {
        an: to.join(", "),
        betreff: subject,
        text: body,
    }
}

fn title(kind: Kind, english: bool) -> &'static str {
    match (kind, english) {
        (Kind::Graduated, false) => "Erinnerung an die nächste Mietstaffel",
        (Kind::Index, false) => "Anpassung der Indexmiete",
        (Kind::Comparable, false) => "Mieterhöhung auf die ortsübliche Vergleichsmiete",
        (Kind::Modernization, false) => "Mieterhöhung nach Modernisierung",
        (Kind::GraduatedAgreement, false) => "Vereinbarung einer Staffelmiete",
        (Kind::IndexAgreement, false) => "Vereinbarung einer Indexmiete",
        (Kind::Free, false) => "Schreiben",
        (Kind::Graduated, true) => "Reminder of the next rent step",
        (Kind::Index, true) => "Adjustment of the index-linked rent",
        (Kind::Comparable, true) => "Rent increase to the local comparative rent",
        (Kind::Modernization, true) => "Rent increase after modernisation",
        (Kind::GraduatedAgreement, true) => "Agreement on a graduated rent",
        (Kind::IndexAgreement, true) => "Agreement on an index-linked rent",
        (Kind::Free, true) => "Letter",
    }
}

/// Adressen aus dem Feld „An“: getrennt durch Komma, Semikolon oder Leerraum
pub fn addresses(input: &str) -> Result<Vec<String>, String> {
    let mut list: Vec<String> = Vec::new();
    for address in input
        .split([',', ';', ' ', '\n', '\r', '\t'])
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        let address = address
            .trim_start_matches('<')
            .trim_end_matches('>')
            .to_owned();
        if !is_address(&address) {
            return Err(format!("„{address}“ ist keine gültige E-Mail-Adresse."));
        }
        if !list.iter().any(|a| a.eq_ignore_ascii_case(&address)) {
            list.push(address);
        }
    }
    if list.is_empty() {
        return Err("Bitte mindestens eine E-Mail-Adresse angeben.".into());
    }
    Ok(list)
}

pub fn is_address(address: &str) -> bool {
    address.split_once('@').is_some_and(|(user, domain)| {
        !user.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !domain.contains('@')
            && !address.contains(char::is_whitespace)
    })
}

/// Legt die Nachrichten mit dem PDF als Anhang an, eine je Adresse
pub async fn queue(
    db: &mut deadpool_postgres::Object,
    letter: i32,
    to: &[(String, String)],
    subject: &str,
    body: &str,
    filename: &str,
    pdf: &[u8],
) -> Result<(), AppError> {
    let tx = db.transaction().await?;
    for (address, name) in to {
        let message: i32 = tx
            .query_one(
                "INSERT INTO mail.messages (reference, to_address, to_name, subject, body)
                 VALUES ($1, $2, $3, $4, $5) RETURNING id",
                &[&format!("letter:{letter}"), address, name, &subject, &body],
            )
            .await?
            .get(0);
        // Eigene Anweisung: in derselben würde die Zugriffsregel die Nachricht nicht sehen
        tx.execute(
            "INSERT INTO mail.message_attachments (message_id, filename, content_type, data)
             VALUES ($1, $2, 'application/pdf', $3)",
            &[&message, &filename, &pdf],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i32, status: &str, to: &str, day: &str) -> Message {
        Message {
            id,
            letter: 7,
            status: status.into(),
            to: to.into(),
            error: if status == "failed" {
                "550 unbekannt".into()
            } else {
                String::new()
            },
            attempts: 0,
            sent_on: day.into(),
            sent_at: String::new(),
            created: String::new(),
        }
    }

    #[test]
    fn summarizes_last_sending_day() {
        let summaries = summarize(vec![
            message(1, "sent", "a@example.org", "01.12.2026"),
            message(2, "sent", "a@example.org", "19.12.2026"),
            message(3, "sent", "b@example.org", "19.12.2026"),
            message(4, "sent", "B@example.org", "19.12.2026"),
        ]);
        let summary = &summaries[&7];
        assert_eq!(
            summary.sent_text(),
            "per Mail verschickt am 19.12.2026 an a@example.org, b@example.org"
        );
        assert_eq!(summary.history.first().map(|m| m.id), Some(4));
    }

    #[test]
    fn failure_is_not_sent() {
        let summaries = summarize(vec![message(1, "failed", "a@example.org", "")]);
        let summary = &summaries[&7];
        assert!(!summary.is_sent());
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.sent_text(), "");
    }

    #[test]
    fn later_success_clears_failure() {
        let summaries = summarize(vec![
            message(1, "failed", "a@example.org", ""),
            message(2, "failed", "b@example.org", ""),
            message(3, "sent", "a@example.org", "19.12.2026"),
            message(4, "queued", "c@example.org", ""),
        ]);
        let summary = &summaries[&7];
        assert!(summary.is_sent());
        assert_eq!(summary.failed.iter().map(|m| m.id).collect::<Vec<_>>(), [2]);
        assert_eq!(summary.pending.len(), 1);
    }

    #[test]
    fn parses_addresses() {
        assert_eq!(
            addresses("a@example.org; <B@example.org>,\nb@example.org").unwrap(),
            ["a@example.org", "B@example.org"]
        );
        assert!(addresses("").is_err());
        assert!(addresses("a@example.org, kaputt").is_err());
        assert!(addresses("a@example").is_err());
        assert!(!is_address("a@.org"));
    }
}
