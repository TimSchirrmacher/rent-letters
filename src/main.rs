mod auto;
mod builder;
mod components;
mod config;
mod contract;
mod date;
mod due;
mod exchange;
mod filters;
mod form;
mod format;
mod legal;
mod mail;
mod migrate;
mod modernization;
mod pages;
mod rent;
mod session;
mod steps;
mod store;
mod tex;
mod vpi;
mod web;

use std::process::ExitCode;

use anyhow::Result;

const USAGE: &str = "\
Verwendung: rent-letters <Befehl>
  run      Weboberfläche starten (Standard)
  health   Fehlercode 1, wenn die Oberfläche nicht antwortet";

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_agreements.sql"),
    include_str!("../migrations/0003_automatic.sql"),
    include_str!("../migrations/0004_modernization.sql"),
    include_str!("../migrations/0005_due.sql"),
    include_str!("../migrations/0006_free.sql"),
    include_str!("../migrations/0007_mail.sql"),
    include_str!("../migrations/0008_compositions.sql"),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] | ["run"] => run(),
        ["health"] => web::health_check("/objekte/schreiben/health"),
        _ => Err(anyhow::anyhow!("unbekannter Befehl\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Fehler: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let config = config::Config::load("rent-letters")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let state = web::AppState::new(&config)?;
        state.files.prepare().await?;
        migrate::migrate(&state.pool, "rent_letters", MIGRATIONS).await;
        auto::spawn(state.clone());
        due::spawn(state.clone());
        mail::spawn(state.clone());
        web::serve(config.port, pages::router(), state).await
    })
}
