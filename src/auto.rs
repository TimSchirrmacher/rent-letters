//! Erzeugt Schreiben selbst, mit Vorlauf vor ihrem Termin: die Erinnerung an die nächste Stufe
//! einer Staffelmiete und die Anpassung einer Indexmiete zum frühestmöglichen Monat. Läuft beim
//! Start, danach stündlich und nach dem Speichern der Einstellungen. Ein Schreiben entsteht je
//! Stufe oder Anpassung nur einmal; gelöschte entstehen beim nächsten Lauf neu. Wie lange ein
//! nicht hinterlegtes Indexschreiben das nächste aufhält, steht in pending.rs.

use std::time::Duration;

use crate::{
    contract::{self, Contract, Sender},
    date::Date,
    form::{Input, Kind},
    pages::{self, Letter},
    pending::{self, Next, Past},
    web::{AppError, Shared},
};

/// Einstellungen aus rent_letters.automation
pub struct Settings {
    pub graduated: bool,
    pub graduated_lead_days: i32,
    pub indexed: bool,
    pub index_lead_days: i32,
    /// „17.12.2026 14:00“, leer vor dem ersten Lauf
    pub last_run: String,
    pub last_result: String,
}

pub async fn settings(db: &impl tokio_postgres::GenericClient) -> Result<Settings, AppError> {
    let row = db
        .query_one(
            "SELECT graduated, graduated_lead_days, indexed, index_lead_days,
                    coalesce(to_char(last_run AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY HH24:MI'), ''),
                    last_result
             FROM rent_letters.automation",
            &[],
        )
        .await?;
    Ok(Settings {
        graduated: row.get(0),
        graduated_lead_days: row.get(1),
        indexed: row.get(2),
        index_lead_days: row.get(3),
        last_run: row.get(4),
        last_result: row.get(5),
    })
}

/// Startet die Läufe im Hintergrund
pub fn spawn(state: Shared) {
    tokio::spawn(async move {
        // Erst nach dem Start der übrigen Dienste, etwa des latex-builder
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            run_logged(&state).await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// Ein Lauf, das Ergebnis steht im Log und in den Einstellungen
pub async fn run_logged(state: &Shared) {
    let result = match run(state).await {
        Ok(result) => result,
        Err(error) => format!("Fehler: {error}"),
    };
    if !result.is_empty() {
        eprintln!("Automatische Schreiben: {result}");
    }
    let stored = async {
        state
            .db()
            .await?
            .execute(
                "UPDATE rent_letters.automation SET last_run = now(), last_result = $1",
                &[&result],
            )
            .await?;
        Ok::<_, AppError>(())
    };
    if let Err(error) = stored.await {
        eprintln!("Ergebnis der Automatik nicht gespeichert: {error}");
    }
}

/// Was zu einem Mietverhältnis fällig ist: Art und Eingaben des Schreibens
struct Due {
    kind: Kind,
    input: Input,
    /// Für das Ergebnis, z. B. „Staffel-Erinnerung 02/2027“
    what: String,
}

async fn run(state: &Shared) -> Result<String, AppError> {
    let db = state.db().await?;
    let settings = settings(&**db).await?;
    if !settings.graduated && !settings.indexed {
        return Ok("ausgeschaltet".into());
    }
    let sender = contract::sender(&**db).await?;
    if !sender.is_complete() {
        return Ok("Absender fehlt, keine Schreiben erzeugt".into());
    }
    let Some(active) = contract::active(&**db).await? else {
        return Ok(contract::NO_ACCESS.into());
    };
    let mut due = Vec::new();
    for item in active {
        let contract = pages::load_contract(&**db, item.id).await?;
        let letters = pages::load_letters(&**db, Some(item.id)).await?;
        let past = pending::load(&**db, Some(item.id)).await?;
        if let Some(next) = next_letter(&contract, &letters, &past, &settings) {
            due.push((contract, next));
        }
    }
    drop(db);
    let (mut made, mut failed) = (Vec::new(), Vec::new());
    for (contract, next) in due {
        match generate(state, &contract, &sender, &next).await? {
            Ok(id) => made.push(format!("{} {} (Nr. {id})", next.what, contract.tenant)),
            Err(errors) => failed.push(format!(
                "{} {}: {}",
                next.what,
                contract.tenant,
                errors.join(" ")
            )),
        }
    }
    let mut result = Vec::new();
    if !made.is_empty() {
        result.push(format!("erzeugt: {}", made.join(", ")));
    }
    if !failed.is_empty() {
        result.push(format!("nicht möglich: {}", failed.join("; ")));
    }
    if result.is_empty() {
        result.push("nichts fällig".into());
    }
    Ok(result.join(". "))
}

async fn generate(
    state: &Shared,
    contract: &Contract,
    sender: &Sender,
    due: &Due,
) -> Result<Result<i32, Vec<String>>, AppError> {
    Ok(
        pages::produce(state, contract, sender, due.kind, &due.input, None, true)
            .await?
            .map(|(id, _)| id)
            .map_err(|outcome| outcome.errors),
    )
}

/// Das Schreiben, das für das Mietverhältnis jetzt fällig ist und noch fehlt
fn next_letter(
    contract: &Contract,
    letters: &[Letter],
    past: &[Past],
    settings: &Settings,
) -> Option<Due> {
    let today = contract.today;
    let month = today.first_of_month();
    let last = letters.first().map(|letter| &letter.inputs);
    let last_of = |kinds: &[Kind]| {
        letters
            .iter()
            .find(|letter| kinds.contains(&letter.kind))
            .map(|letter| (letter.kind, &letter.inputs))
    };
    match contract.history.kind_at(month) {
        "graduated" if settings.graduated => {
            let mut input =
                Input::prefill(Kind::Graduated, contract, last, last_of(&[Kind::Graduated]));
            let step = Date::parse_month(&input.ab)?;
            let lead = i64::from(settings.graduated_lead_days);
            let exists = letters
                .iter()
                .any(|letter| letter.kind == Kind::Graduated && letter.effective == step);
            // Ohne künftige Stufe ist die letzte vorbelegt, an sie erinnert niemand mehr
            if exists || step <= month || today < step.add_days(-lead) {
                return None;
            }
            // Die Stufe steht schon in der Eingangskontrolle
            input.hinterlegen = String::new();
            input.aktion = "erzeugen".into();
            Some(Due {
                kind: Kind::Graduated,
                input,
                what: format!("Staffel-Erinnerung {}", step.short_month()),
            })
        }
        "index" if settings.indexed => {
            let possibility = contract
                .history
                .next_possible(today)
                .filter(|possibility| possibility.kind == "index")?;
            let effective = match pending::next(past, Kind::Index, possibility.since, today) {
                Next::First => possibility.effective,
                Next::Waiting => return None,
                Next::Again { from, .. } => possibility.effective.max(from),
            };
            // Letzter Tag, an dem die Erklärung für diesen Monat zugehen muss
            let deadline = effective.add_months(-2).last_of_month();
            let lead = i64::from(settings.index_lead_days);
            if today < deadline.add_days(-lead) {
                return None;
            }
            let mut input = Input::prefill(
                Kind::Index,
                contract,
                last,
                last_of(&[Kind::Index, Kind::IndexAgreement]),
            );
            input.zugang = deadline.max(today).iso();
            // Die Zusammensetzung der Miete zu diesem Zugang
            input.zusammensetzung.clear();
            input.fill_composition(Kind::Index, contract);
            input.hinterlegen = String::new();
            input.aktion = "erzeugen".into();
            // Automatisch nur Erhöhungen: eine Senkung verlangt der Mieter, sie bleibt manuell
            let value = |text: &str| crate::format::parse_amount(text, false).ok().flatten();
            if let (Some(old), Some(new)) = (value(&input.index_alt), value(&input.index_neu))
                && new <= old
            {
                return None;
            }
            Some(Due {
                kind: Kind::Index,
                input,
                what: format!("Indexanpassung {}", effective.short_month()),
            })
        }
        _ => None,
    }
}
