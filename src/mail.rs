//! Versand der Schreiben per Mail über den Service mail. rent-letters legt die Nachricht mit
//! dem PDF als Anhang in `mail.messages` an (Rolle `mail_client`, Verweis `letter:<id>`), mail
//! verschickt sie über SMTP. Der Stand kommt aus `mail.messages`. Verschickte Mails stehen
//! zusätzlich in `rent_letters.letters` (`mailed_at`, `mailed_to`), damit tasks die Aufgabe zum
//! Verschicken erledigen kann. Abgeglichen wird bei jeder Seite und jede Minute.

use std::collections::HashMap;

pub use common::mail::*;
use tokio_postgres::GenericClient;

use crate::{
    contract::Sender,
    deposit,
    form::Kind,
    overdue,
    pages::Letter,
    web::{AppError, Shared},
};

/// Stand je Schreiben, siehe [`common::mail::summaries`]
pub async fn summaries(
    db: &impl GenericClient,
    letter: Option<i32>,
) -> Result<HashMap<i32, Summary>, AppError> {
    common::mail::summaries(db, "rent_letters", letter).await
}

/// Gleicht den Versand jede Minute ab
pub fn spawn(state: Shared) {
    common::mail::spawn(state, "rent_letters");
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
        Kind::Deposit => deposit::title(letter.inputs.language()).into(),
        Kind::Reminder => {
            let title = overdue::stage_label(&letter.inputs.mahn_stufe, letter.inputs.language());
            format!("{title}{}{date}", if english { ", " } else { " vom " })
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
        (Kind::Free | Kind::Reminder, false) => "Schreiben",
        (Kind::Deposit, false) => "Kautionsabrechnung",
        (Kind::Graduated, true) => "Reminder of the next rent step",
        (Kind::Index, true) => "Adjustment of the index-linked rent",
        (Kind::Comparable, true) => "Rent increase to the local comparative rent",
        (Kind::Modernization, true) => "Rent increase after modernisation",
        (Kind::GraduatedAgreement, true) => "Agreement on a graduated rent",
        (Kind::IndexAgreement, true) => "Agreement on an index-linked rent",
        (Kind::Free | Kind::Reminder, true) => "Letter",
        (Kind::Deposit, true) => "Deposit statement",
    }
}
