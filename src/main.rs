mod auto;
mod contract;
mod deposit;
mod due;
mod form;
mod mail;
mod modernization;
mod overdue;
mod pages;
mod pending;
mod rent;
#[cfg(test)]
mod tests;
mod tex;
mod vpi;
mod web;

use std::process::ExitCode;

use anyhow::Result;
use common::{
    builder, cli, components, config, date, exchange, filters, format, legal, migrate, session,
    steps, store,
};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_agreements.sql"),
    include_str!("../migrations/0003_automatic.sql"),
    include_str!("../migrations/0004_modernization.sql"),
    include_str!("../migrations/0005_due.sql"),
    include_str!("../migrations/0006_free.sql"),
    include_str!("../migrations/0007_mail.sql"),
    include_str!("../migrations/0008_compositions.sql"),
    include_str!("../migrations/0009_tenancy_reform.sql"),
    include_str!("../migrations/0010_repeat.sql"),
    include_str!("../migrations/0011_pending.sql"),
    include_str!("../migrations/0012_mail_returned.sql"),
    include_str!("../migrations/0013_reminder.sql"),
    include_str!("../migrations/0014_deposit.sql"),
];

fn main() -> ExitCode {
    cli::server("rent-letters", "/objekte/schreiben/health", run)
}

async fn run() -> Result<()> {
    let config = config::LetterConfig::load("rent-letters")?;
    let state = web::AppState::new(&config)?;
    state.files.prepare().await?;
    migrate::migrate(&state.pool, "rent_letters", MIGRATIONS).await;
    auto::spawn(state.clone());
    due::spawn(state.clone());
    mail::spawn(state.clone());
    web::serve(&web::UI, config.port, pages::router(), state).await
}
