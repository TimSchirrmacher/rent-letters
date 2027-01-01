//! Seiten unter /objekte/schreiben/: Übersicht, Formular je Art, Schreiben mit PDF, Absender
//! und Vorlagen.

use askama::Template;
use axum::{
    Form, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::header,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use common::tone::Tone;
use serde::Deserialize;
use tokio_postgres::GenericClient;

use crate::{
    builder::BuildError,
    components::{self, UnitPart},
    contract::{self, Active, Contract, NO_ACCESS, Sender, is_missing_access},
    date::Date,
    deposit,
    exchange::{Cell, FormatQuery, Table},
    filters,
    form::{self, Draft, Entries, Input, Kind, Outcome},
    format::euro,
    mail::{self, Summary},
    overdue, rent,
    session::encode,
    steps, store,
    tex::TEMPLATES,
    web::{self, AppError, PageResult, Shared, render},
};

const BASE: &str = "/objekte/schreiben";
/// Größte eigene Vorlage
const TEMPLATE_LIMIT: usize = 256 * 1024;

pub fn router() -> Router<Shared> {
    Router::new()
        .route(
            "/objekte/schreiben",
            get(|| async { Redirect::to("/objekte/schreiben/") }),
        )
        .route("/objekte/schreiben/", get(overview))
        .route("/objekte/schreiben/export", get(export))
        .route("/objekte/schreiben/neu", get(new_form).post(create))
        .route(
            "/objekte/schreiben/absender",
            get(sender_page).post(save_sender),
        )
        .route("/objekte/schreiben/automatik", post(save_automation))
        .route("/objekte/schreiben/vorlagen", get(templates_page))
        .route(
            "/objekte/schreiben/vorlagen/{name}",
            get(template_download)
                .post(template_upload)
                .layer(DefaultBodyLimit::max(TEMPLATE_LIMIT + 16 * 1024)),
        )
        .route(
            "/objekte/schreiben/vorlagen/{name}/zuruecksetzen",
            post(template_reset),
        )
        .route("/objekte/schreiben/{id}", get(letter_page))
        .route("/objekte/schreiben/{id}/pdf", get(pdf))
        .route("/objekte/schreiben/{id}/tex", get(tex))
        .route(
            "/objekte/schreiben/{id}/bearbeiten",
            get(edit_form).post(update),
        )
        .route("/objekte/schreiben/{id}/hinterlegen", post(record))
        .route("/objekte/schreiben/{id}/verschickt", post(mark_posted))
        .route("/objekte/schreiben/{id}/aufgeben", post(give_up))
        .route("/objekte/schreiben/{id}/loeschen", post(delete))
        .route("/objekte/schreiben/{id}/mail", post(draft_mail))
        .route("/objekte/schreiben/{id}/versand", get(mail_status))
}

fn redirect_with(path: &str, notice: &str) -> Response {
    Redirect::to(&format!("{path}?hinweis={}", encode(notice))).into_response()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NoticeQuery {
    hinweis: String,
    vertrag: Option<i32>,
    /// Neues Schreiben: nur Mietverhältnisse dieses Objekts, leer = alle
    objekt: String,
    /// Absender: zurück zu dieser Seite nach dem Speichern
    zurueck: String,
}

/// Nur eigene Seiten als Ziel nach dem Speichern
fn back_path(path: &str) -> Option<String> {
    let valid = path.starts_with("/objekte/schreiben/")
        && !path.contains("//")
        && path.chars().all(|c| c.is_ascii_graphic() && c != '\\');
    valid.then(|| path.to_owned())
}

/// Änderung der Miete mit Vorzeichen, z. B. „+26,25 €“
fn signed(cents: i64) -> String {
    let sign = if cents < 0 { "−" } else { "+" };
    format!("{sign}{}", euro(cents.abs()))
}

fn reason_label(reason: &str) -> &'static str {
    match reason {
        "contract" => "Mietvertrag",
        "graduated" => "Staffel",
        "index" => "Index",
        "comparable" => "Vergleichsmiete",
        "modernization" => "Modernisierung",
        "prepayment" => "Vorauszahlung",
        "other" => "Sonstiges",
        _ => "",
    }
}

// Übersicht

struct LetterRow {
    id: i32,
    contract_id: i32,
    kind: &'static str,
    tenant: String,
    unit: String,
    property: String,
    date: String,
    effective: String,
    old: String,
    new: String,
    recorded: bool,
    dropped: bool,
    /// Staffel-Erinnerung: die Stufe steht schon in der Eingangskontrolle
    reminder: bool,
    automatic: bool,
    /// „bis 28.12.2026 zustellen“, leer ohne Frist
    send_by: String,
    /// Freies Schreiben: ohne Miete, mit Betreff
    free: bool,
    subject: String,
    /// Mailversand: Tag und Adressen des letzten Versands, leer = nicht per Mail verschickt
    mailed_on: String,
    mailed_to: String,
    /// Auf anderem Weg verschickt am
    posted_on: String,
    /// Mail wartet im Postausgang
    mail_pending: bool,
    /// Seite des Entwurfs im Postfach, leer = keiner
    mail_draft: String,
    /// Mail ist fehlgeschlagen
    mail_failed: bool,
}

#[derive(Template)]
#[template(path = "overview.html")]
struct OverviewPage {
    nav: &'static str,
    errors: Vec<String>,
    notice: String,
    letters: Vec<LetterRow>,
    contracts: Vec<Active>,
    linked: bool,
    sender_ok: bool,
    filter: Option<i32>,
    /// Gefiltertes Mietverhältnis, z. B. „Anna Muster · WE 1 · Musterstraße 1“
    filter_label: String,
    /// Objekte zur Auswahl über „Neues Schreiben“: Name und ob gewählt
    properties: Vec<(String, bool)>,
    automation: crate::auto::Settings,
}

const LETTER_COLUMNS: &str = "id, contract_id, kind, tenant, unit, property,
    to_char(letter_date, 'YYYY-MM-DD'), to_char(effective_month, 'YYYY-MM-DD'),
    round(old_base * 100)::bigint, round(new_base * 100)::bigint,
    round(prepayment * 100)::bigint, recorded, file, note, inputs,
    to_char(created_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY HH24:MI'),
    to_char(updated_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY HH24:MI'), automatic,
    to_char(send_by, 'YYYY-MM-DD'),
    coalesce(to_char(mailed_at AT TIME ZONE 'Europe/Berlin', 'DD.MM.YYYY'), ''), mailed_to,
    to_char(posted_on, 'YYYY-MM-DD'),
    to_char(dropped_at AT TIME ZONE 'Europe/Berlin', 'YYYY-MM-DD')";

pub(crate) struct Letter {
    pub(crate) id: i32,
    pub(crate) contract_id: i32,
    pub(crate) kind: Kind,
    pub(crate) tenant: String,
    pub(crate) unit: String,
    pub(crate) property: String,
    pub(crate) date: Date,
    pub(crate) effective: Date,
    pub(crate) old_base: i64,
    pub(crate) new_base: i64,
    pub(crate) prepayment: i64,
    pub(crate) recorded: bool,
    pub(crate) file: String,
    pub(crate) note: String,
    pub(crate) inputs: Input,
    pub(crate) created: String,
    pub(crate) updated: String,
    /// Von der Automatik erzeugt
    pub(crate) automatic: bool,
    /// Beim Mieter spätestens am
    pub(crate) send_by: Option<Date>,
    /// Zuletzt per Mail verschickt am (TT.MM.JJJJ, leer = nie) an
    pub(crate) mailed_on: String,
    pub(crate) mailed_to: String,
    /// Auf anderem Weg verschickt am, z. B. mit der Post
    pub(crate) posted_on: Option<Date>,
    /// Nicht weiterverfolgt seit
    pub(crate) dropped_on: Option<Date>,
}

impl Letter {
    /// Die neue Miete kann noch kommen, steht aber nicht in der Eingangskontrolle
    fn is_pending(&self) -> bool {
        self.kind.records() && !self.recorded && self.dropped_on.is_none()
    }
}

fn letter_from(row: &tokio_postgres::Row) -> Result<Letter, AppError> {
    let date =
        |index: usize| Date::parse(row.get(index)).ok_or_else(|| anyhow::anyhow!("Datum unlesbar"));
    let kind: &str = row.get(2);
    Ok(Letter {
        id: row.get(0),
        contract_id: row.get(1),
        kind: Kind::from_code(kind).ok_or_else(|| anyhow::anyhow!("unbekannte Art {kind}"))?,
        tenant: row.get(3),
        unit: row.get(4),
        property: row.get(5),
        date: date(6)?,
        effective: date(7)?,
        old_base: row.get(8),
        new_base: row.get(9),
        prepayment: row.get(10),
        recorded: row.get(11),
        file: row.get(12),
        note: row.get(13),
        inputs: Input::from_json(row.get(14)),
        created: row.get(15),
        updated: row.get(16),
        automatic: row.get(17),
        send_by: row.get::<_, Option<&str>>(18).and_then(Date::parse),
        mailed_on: row.get(19),
        mailed_to: row.get(20),
        posted_on: row.get::<_, Option<&str>>(21).and_then(Date::parse),
        dropped_on: row.get::<_, Option<&str>>(22).and_then(Date::parse),
    })
}

pub(crate) async fn load_letters(
    db: &impl GenericClient,
    contract: Option<i32>,
) -> Result<Vec<Letter>, AppError> {
    db.query(
        &format!(
            "SELECT {LETTER_COLUMNS} FROM rent_letters.letters
             WHERE $1::int IS NULL OR contract_id = $1
             ORDER BY letter_date DESC, id DESC"
        ),
        &[&contract],
    )
    .await?
    .iter()
    .map(letter_from)
    .collect()
}

async fn load_letter(db: &impl GenericClient, id: i32) -> Result<Letter, AppError> {
    let row = db
        .query_opt(
            &format!("SELECT {LETTER_COLUMNS} FROM rent_letters.letters WHERE id = $1"),
            &[&id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    letter_from(&row)
}

async fn overview(State(state): State<Shared>, Query(query): Query<NoticeQuery>) -> PageResult {
    let db = state.db().await?;
    // Zuerst abgleichen, damit die Liste den neuesten Versand zeigt
    let mails = mail::summaries(&**db, None).await?;
    let letters = load_letters(&**db, query.vertrag).await?;
    let contracts = contract::active(&**db).await?;
    let sender = contract::sender(&**db).await?;
    let linked = contracts.is_some();
    let filter_label = query
        .vertrag
        .and_then(|id| {
            let parts = match contracts.iter().flatten().find(|c| c.id == id) {
                Some(c) => vec![c.tenant.clone(), c.unit.clone(), c.property.clone()],
                None => {
                    let l = letters.iter().find(|l| l.contract_id == id)?;
                    vec![l.tenant.clone(), l.unit.clone(), l.property.clone()]
                }
            };
            Some(
                parts
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
        })
        .unwrap_or_default();
    let mut properties: Vec<(String, bool)> = Vec::new();
    for c in contracts.iter().flatten() {
        if !c.property.is_empty() && !properties.iter().any(|(name, _)| *name == c.property) {
            properties.push((c.property.clone(), c.property == query.objekt));
        }
    }
    properties.sort();
    let contracts = contracts.map(|mut contracts| {
        if properties.iter().any(|(_, selected)| *selected) {
            contracts.retain(|c| c.property == query.objekt);
        }
        contracts
    });
    render(&OverviewPage {
        nav: "objekte",
        errors: if linked {
            Vec::new()
        } else {
            vec![NO_ACCESS.into()]
        },
        notice: query.hinweis,
        letters: letters
            .into_iter()
            .map(|letter| LetterRow {
                id: letter.id,
                contract_id: letter.contract_id,
                kind: letter.kind.label(),
                tenant: letter.tenant,
                unit: letter.unit,
                property: letter.property,
                date: letter.date.to_string(),
                effective: letter.effective.short_month(),
                old: euro(letter.old_base),
                new: euro(letter.new_base),
                recorded: letter.recorded,
                dropped: letter.dropped_on.is_some(),
                posted_on: letter.posted_on.map(|d| d.to_string()).unwrap_or_default(),
                reminder: letter.kind == Kind::Graduated,
                free: !letter.kind.has_rent(),
                subject: subject(letter.kind, &letter.inputs),
                automatic: letter.automatic,
                send_by: letter
                    .send_by
                    .map(|date| format!("zustellen bis {date}"))
                    .unwrap_or_default(),
                mail_pending: mails.get(&letter.id).is_some_and(|m| !m.pending.is_empty()),
                mail_failed: mails.get(&letter.id).is_some_and(|m| !m.failed.is_empty()),
                mail_draft: mails
                    .get(&letter.id)
                    .and_then(|m| m.drafts.first())
                    .map(mail::Message::href)
                    .unwrap_or_default(),
                mailed_on: letter.mailed_on,
                mailed_to: letter.mailed_to,
            })
            .collect(),
        contracts: contracts.unwrap_or_default(),
        linked,
        sender_ok: sender.is_complete(),
        filter: query.vertrag,
        filter_label,
        properties,
        automation: crate::auto::settings(&**db).await?,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AutomationForm {
    staffel: String,
    staffel_tage: String,
    index: String,
    index_tage: String,
}

/// Speichert die Einstellungen der Automatik und startet gleich einen Lauf
async fn save_automation(
    State(state): State<Shared>,
    Form(form): Form<AutomationForm>,
) -> PageResult {
    let days = |text: &str, label: &str| -> Result<i32, String> {
        text.trim()
            .parse::<i32>()
            .ok()
            .filter(|days| (0..=365).contains(days))
            .ok_or_else(|| format!("Vorlauf {label}: bitte 0 bis 365 Tage angeben."))
    };
    let (graduated_days, index_days) = match (
        days(&form.staffel_tage, "Staffel-Erinnerung"),
        days(&form.index_tage, "Indexanpassung"),
    ) {
        (Ok(graduated), Ok(index)) => (graduated, index),
        (Err(message), _) | (_, Err(message)) => {
            return Ok(redirect_with(&format!("{BASE}/"), &message));
        }
    };
    state
        .db()
        .await?
        .execute(
            "UPDATE rent_letters.automation SET graduated = $1, graduated_lead_days = $2,
                 indexed = $3, index_lead_days = $4",
            &[
                &(form.staffel == "ja"),
                &graduated_days,
                &(form.index == "ja"),
                &index_days,
            ],
        )
        .await?;
    crate::auto::run_logged(&state).await;
    let result = crate::auto::settings(&**state.db().await?)
        .await?
        .last_result;
    Ok(redirect_with(
        &format!("{BASE}/"),
        &format!("Einstellungen gespeichert. Lauf: {result}."),
    ))
}

async fn export(State(state): State<Shared>, Query(query): Query<FormatQuery>) -> PageResult {
    let db = state.db().await?;
    let mut table = Table::new(
        "mietanpassungsschreiben",
        &[
            "id",
            "art",
            "mieter",
            "einheit",
            "objekt",
            "datum",
            "ab",
            "kaltmiete_alt",
            "kaltmiete_neu",
            "vorauszahlung",
            "hinterlegt",
            "datei",
            "vertrag_id",
            "betreff",
            "per_mail_am",
            "per_mail_an",
            "per_post_am",
            "nicht_weiterverfolgt_am",
        ],
    );
    for letter in load_letters(&**db, None).await? {
        // Ein freies Schreiben hat keine Miete
        let money = |cents: i64| Cell::Money(letter.kind.has_rent().then_some(cents));
        table.rows.push(vec![
            Cell::Int(Some(letter.id.into())),
            Cell::Text(Some(letter.kind.label().into())),
            Cell::Text(Some(letter.tenant)),
            Cell::Text(Some(letter.unit)),
            Cell::Text(Some(letter.property)),
            Cell::Text(Some(letter.date.iso())),
            Cell::Text(letter.kind.has_rent().then(|| letter.effective.iso())),
            money(letter.old_base),
            money(letter.new_base),
            money(letter.prepayment),
            Cell::Text(Some(if letter.recorded { "ja" } else { "nein" }.into())),
            Cell::Text(Some(format!("{}.pdf", letter.file))),
            Cell::Int(Some(letter.contract_id.into())),
            Cell::Text(Some(letter.inputs.betreff.trim().to_owned())),
            Cell::Text(Date::parse(&letter.mailed_on).map(Date::iso)),
            Cell::Text(Some(letter.mailed_to)),
            Cell::Text(letter.posted_on.map(Date::iso)),
            Cell::Text(letter.dropped_on.map(Date::iso)),
        ]);
    }
    table.download(&query.format)
}

// Formular

struct AmountRow {
    from: String,
    base: String,
    /// „davon Stellplatz 3: 40,00 €, Wohnung: 640,00 €“
    split: String,
    prepayment: String,
    reason: &'static str,
    future: bool,
}

#[derive(Template)]
#[template(path = "form.html")]
struct FormPage {
    nav: &'static str,
    errors: Vec<String>,
    warnings: Vec<String>,
    facts: Vec<(String, String)>,
    /// Zusammensetzung der Miete: Bezeichnung, bisher, neu
    composition: Vec<(String, String, String)>,
    checked: bool,
    art: &'static str,
    label: &'static str,
    /// Adresse, Bezeichnung und ob die Art zur Vertragsart passt
    kinds: Vec<(&'static str, &'static str, bool)>,
    contract_id: i32,
    tenant: String,
    unit: String,
    property: String,
    amounts: Vec<AmountRow>,
    /// Vertragsart heute, z. B. „Staffelmiete bis 06/2027“, leer bei normalem Mietvertrag
    term: String,
    /// Nächste rechtliche Möglichkeit einer Erhöhung
    possible: String,
    input: Input,
    /// Auswahl der Ansprache: Wert und Beschriftung
    tones: [(&'static str, &'static str); 3],
    action: String,
    letter_id: Option<i32>,
    sender_ok: bool,
    /// Adresse dieser Seite für den Link zum Absender, kodiert
    back: String,
    /// Amtliche Indexwerte, z. B. „VPI 2020 = 100, zuletzt 11/2026: 124,3“, leer ohne index-sync
    official: String,
    /// Relevante Indexwerte für Indexmiete und Indexvereinbarung, neueste zuerst
    index_rows: Vec<IndexRow>,
    /// Berechnete Werte der Indexmiete
    preview: form::IndexPreview,
    /// Staffel-Erinnerung: Stufen aus der Eingangskontrolle zur Auswahl, leer = von Hand
    steps: Vec<StepOption>,
    /// Kaltmiete der gewählten Stufe und davor, leer ohne Auswahl
    step_new: String,
    step_old: String,
    /// Zusammensetzung der Miete: Zeilen der Komponenten und eine leere als Vorlage
    component_rows: Vec<components::Row>,
    component_blank: components::Row,
    component_kinds: [(&'static str, &'static str, &'static str); 3],
    unit_parts: Vec<UnitPart>,
    /// Summen darunter: Bezeichnung, Betrag
    rent_summary: Vec<(String, String)>,
    /// Staffelvereinbarung: Zeilen der Stufen und eine leere als Vorlage
    step_rows: Vec<steps::Row>,
    step_blank: steps::Row,
    /// Vergleichswohnungen aus dem eigenen Bestand: Einheit, Zeile, schon übernommen
    comparables: Vec<(i32, String, bool)>,
    /// Vergleichsmiete: berechnete Grenzen
    limits: form::Limits,
    /// Vergleichsmiete aus der Begründung für den Platzhalter, z. B. „9,50“
    derived_comparable: String,
    /// Modernisierung: Sperre nach einem vereinfachten Verfahren bis, leer ohne Sperre
    blocked_until: String,
    /// Seit wann Mietrecht II gilt, leer: noch nicht in Kraft
    reform: String,
    /// Der Rückstand reicht für eine fristlose Kündigung, leer = nein
    termination: String,
    /// Ohne Rückstand in der Eingangskontrolle
    no_arrears: bool,
    /// Ohne Kaution in der Eingangskontrolle
    no_deposit: bool,
    /// Abzüge der Kautionsabrechnung und eine leere Zeile
    deduction_rows: Vec<deposit::Row>,
    deduction_blank: deposit::Row,
}

/// Betreff eines freien Schreibens, bei einer Mahnung Stufe, Betrag und Frist, bei einer
/// Kautionsabrechnung ihr Ergebnis
fn subject(kind: Kind, input: &Input) -> String {
    match kind {
        Kind::Reminder => overdue::summary(input),
        Kind::Deposit => deposit::summary(input),
        _ => input.betreff.trim().to_owned(),
    }
}

struct StepOption {
    value: String,
    label: String,
    selected: bool,
}

/// Zeile der Tabelle mit den Indexwerten
#[derive(Debug, PartialEq, Eq)]
struct IndexRow {
    month: String,
    value: String,
    /// Änderung gegenüber dem bisherigen Wert, z. B. „+6,91 %“, leer ohne bisherigen Wert
    change: String,
    /// „bisher“, „neu“ oder leer
    mark: &'static str,
    /// Lücke zur Zeile davor
    gap: bool,
}

/// Die letzten 13 veröffentlichten Monate (also auch der Vorjahresmonat des neuesten) und dazu
/// der bisherige und der neue Monat, neueste zuerst. Ohne index-sync leer.
fn index_rows(
    vpi: Option<&crate::vpi::Vpi>,
    old: Option<Date>,
    new: Option<Date>,
) -> Vec<IndexRow> {
    let Some(vpi) = vpi else {
        return Vec::new();
    };
    let new = new.or_else(|| vpi.latest().map(|(month, _)| month));
    let old_value = old.and_then(|month| vpi.get(month));
    let mut months: Vec<Date> = vpi
        .values
        .iter()
        .rev()
        .take(13)
        .map(|(month, _)| *month)
        .collect();
    months.extend(
        old.iter()
            .chain(new.iter())
            .map(|month| month.first_of_month()),
    );
    months.sort_unstable_by(|a, b| b.cmp(a));
    months.dedup();
    let tenths = |value: i64| format!("{},{}", value / 100, value % 100 / 10);
    let mut previous: Option<Date> = None;
    months
        .into_iter()
        .filter_map(|month| {
            let value = vpi.get(month)?;
            let gap = previous.is_some_and(|before| month.add_months(1) != before);
            previous = Some(month);
            let change = match old_value {
                Some(old) if old > 0 => {
                    let percent = crate::legal::percent_change(old, value);
                    let sign = if percent < 0 { "−" } else { "+" };
                    let percent = percent.abs();
                    format!("{sign}{},{:02} %", percent / 100, percent % 100)
                }
                _ => String::new(),
            };
            Some(IndexRow {
                month: month.short_month(),
                value: tenths(value),
                change,
                mark: if Some(month) == old.map(Date::first_of_month) {
                    "bisher"
                } else if Some(month) == new.map(Date::first_of_month) {
                    "neu"
                } else {
                    ""
                },
                gap,
            })
        })
        .collect()
}

fn form_page(
    kind: Kind,
    contract: &Contract,
    mut input: Input,
    outcome: Option<Outcome>,
    letter_id: Option<i32>,
    sender_ok: bool,
) -> PageResult {
    let month = contract.today.first_of_month();
    // Ältere Schreiben: Zusammensetzung aus der Eingangskontrolle
    input.fill_composition(kind, contract);
    let outcome = outcome.unwrap_or_default();
    let checked = !outcome.facts.is_empty() || !outcome.errors.is_empty();
    let action = match letter_id {
        Some(id) => format!("{BASE}/{id}/bearbeiten"),
        None => format!("{BASE}/neu?vertrag={}&art={}", contract.id, kind.slug()),
    };
    let series = contract.series(&input.index_basis);
    let index_rows = match kind {
        Kind::Index => index_rows(
            series.as_deref(),
            Date::parse_month(&input.index_alt_monat)
                .or_else(|| contract.history.index_reference().map(|(_, month)| month)),
            Date::parse_month(&input.index_neu_monat),
        ),
        Kind::IndexAgreement => index_rows(
            series.as_deref(),
            None,
            Date::parse_month(&input.index_alt_monat),
        ),
        _ => Vec::new(),
    };
    let (mut steps, mut step_new, mut step_old) = (Vec::new(), String::new(), String::new());
    if kind == Kind::Graduated {
        for (from, base, before) in form::graduated_steps(contract) {
            let selected = from.iso_month() == input.ab;
            if selected {
                (step_new, step_old) = (euro(base), euro(before));
            }
            steps.push(StepOption {
                value: from.iso_month(),
                label: format!(
                    "{}: {} ({}){}",
                    from.short_month(),
                    euro(base),
                    signed(base - before),
                    if from <= month { ", zuletzt" } else { "" }
                ),
                selected,
            });
        }
    }
    let comparables = if kind == Kind::Comparable {
        contract
            .comparables
            .iter()
            .map(|own| {
                let taken = input.wohnungen.lines().any(|line| line.trim() == own.line);
                (own.unit_id, own.line.clone(), taken)
            })
            .collect()
    } else {
        Vec::new()
    };
    let limits = if kind == Kind::Comparable {
        form::evaluate(kind, &input, contract, &contract::Sender::default())
            .limits
            .unwrap_or_default()
    } else {
        form::Limits::default()
    };
    let preview = if kind == Kind::Index {
        form::index_preview(&input, contract)
    } else {
        form::IndexPreview::default()
    };
    let derived_comparable = form::derived_comparable(&input)
        .map(|(value, _)| crate::format::amount(value))
        .unwrap_or_default();
    let blocked_until = if kind == Kind::Modernization {
        form::modernization_block(&input, contract)
            .map(|letter| letter.blocked_until().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };
    render(&FormPage {
        nav: "objekte",
        errors: outcome.errors,
        warnings: outcome.warnings,
        facts: outcome.facts,
        composition: outcome.composition,
        checked,
        art: kind.slug(),
        label: kind.label(),
        kinds: Kind::choices(contract.history.kind_at(month)),
        contract_id: contract.id,
        tenant: contract.tenant.clone(),
        unit: contract.unit.clone(),
        property: contract.property.clone(),
        amounts: contract
            .history
            .amounts
            .iter()
            .map(|amount| AmountRow {
                from: amount.from.short_month(),
                base: euro(amount.base),
                split: split(amount),
                prepayment: euro(amount.prepayment),
                reason: reason_label(&amount.reason),
                future: amount.from > month,
            })
            .collect(),
        term: contract::term_label(&contract.history, month),
        possible: contract
            .history
            .next_possible(contract.today)
            .map(|possibility| possibility.describe(contract.today))
            .unwrap_or_default(),
        component_rows: components::rows(&input.komponenten, input.aktion == components::ADD),
        component_blank: components::rows(&[], true).remove(0),
        component_kinds: components::KINDS,
        unit_parts: contract.unit_parts.clone(),
        rent_summary: if kind.has_composition() {
            rent::summary(kind, &input, contract)
        } else {
            Vec::new()
        },
        step_rows: steps::rows(&input.stufen, input.aktion == steps::ADD),
        step_blank: steps::rows(&[], true).remove(0),
        deduction_rows: deposit::rows(&input.kaution_abzuege, input.aktion == deposit::ADD),
        deduction_blank: deposit::rows(&[], true).remove(0),
        no_deposit: contract.deposit.kind.is_empty(),
        input,
        tones: Tone::choices(),
        back: encode(&action),
        official: series
            .as_deref()
            .map(crate::vpi::Vpi::describe)
            .unwrap_or_default(),
        index_rows,
        preview,
        steps,
        step_new,
        step_old,
        derived_comparable,
        blocked_until,
        reform: contract
            .reform
            .map(|since| since.to_string())
            .unwrap_or_default(),
        termination: contract.arrears.termination.clone(),
        no_arrears: contract.arrears.total == 0,
        comparables,
        limits,
        action,
        letter_id,
        sender_ok,
    })
}

/// „davon Stellplatz 3: 40,00 €, Wohnung: 640,00 €“, leer ohne Komponenten
fn split(amount: &crate::legal::Amount) -> String {
    if amount.parts.is_empty() {
        return String::new();
    }
    let mut items: Vec<String> = amount
        .parts
        .iter()
        .map(|part| format!("{}: {}", part.name, euro(part.rent)))
        .collect();
    items.push(format!(
        "Wohnung: {}",
        euro(amount.base - amount.parts_total())
    ));
    format!("davon {}", items.join(", "))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NewQuery {
    vertrag: Option<i32>,
    art: String,
}

pub(crate) async fn load_contract(db: &impl GenericClient, id: i32) -> Result<Contract, AppError> {
    match contract::load(db, id).await {
        Ok(Some(contract)) => Ok(contract),
        Ok(None) => Err(AppError::NotFound),
        Err(AppError::Internal(error))
            if error
                .downcast_ref::<tokio_postgres::Error>()
                .is_some_and(is_missing_access) =>
        {
            Err(AppError::Internal(error.context(NO_ACCESS)))
        }
        Err(error) => Err(error),
    }
}

/// Art aus der Adresse, sonst passend zur Vertragsart
/// Die gewünschte Art, wenn sie zur Vertragsart passt, sonst die passende Standard-Art
fn kind_for(art: &str, contract: &Contract) -> Kind {
    let term = contract.history.kind_at(contract.today.first_of_month());
    Kind::from_slug(art)
        .filter(|kind| kind.allowed(term))
        .unwrap_or(match term {
            "graduated" => Kind::Graduated,
            "index" => Kind::Index,
            _ => Kind::Comparable,
        })
}

async fn new_form(State(state): State<Shared>, Query(query): Query<NewQuery>) -> PageResult {
    let Some(id) = query.vertrag else {
        return Ok(Redirect::to(&format!("{BASE}/")).into_response());
    };
    let db = state.db().await?;
    let contract = load_contract(&**db, id).await?;
    let kind = kind_for(&query.art, &contract);
    let previous = load_letters(&**db, Some(id)).await?;
    let last = previous.first().map(|letter| &letter.inputs);
    // Für eine Indexanpassung zählt auch der Ausgangswert einer Indexvereinbarung
    let last_same_kind = previous
        .iter()
        .find(|letter| {
            letter.kind == kind || (kind == Kind::Index && letter.kind == Kind::IndexAgreement)
        })
        .map(|letter| (letter.kind, &letter.inputs));
    let mut input = Input::prefill(kind, &contract, last, last_same_kind);
    if let Some(earlier) = previous
        .iter()
        .find(|letter| kind == Kind::Reminder && letter.kind == kind)
    {
        let sent = !earlier.mailed_on.is_empty() || earlier.posted_on.is_some();
        overdue::escalate(&mut input, &earlier.inputs, sent);
    }
    let sender = contract::sender(&**db).await?;
    if kind == Kind::Free {
        input.ort = sender.city.trim().to_owned();
    }
    form_page(kind, &contract, input, None, None, sender.is_complete())
}

async fn create(
    State(state): State<Shared>,
    Query(query): Query<NewQuery>,
    Form(fields): Form<Vec<(String, String)>>,
) -> PageResult {
    let input = input_from(fields);
    let id = query.vertrag.ok_or(AppError::NotFound)?;
    let kind = Kind::from_slug(&query.art).ok_or(AppError::NotFound)?;
    submit(&state, id, kind, input, None).await
}

async fn edit_form(State(state): State<Shared>, Path(id): Path<i32>) -> PageResult {
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    let mut contract = load_contract(&**db, letter.contract_id).await?;
    contract.letter_id = Some(id);
    let mut input = letter.inputs;
    input.hinterlegen = if letter.recorded {
        "ja".into()
    } else {
        String::new()
    };
    let sender = contract::sender(&**db).await?;
    form_page(
        letter.kind,
        &contract,
        input,
        None,
        Some(id),
        sender.is_complete(),
    )
}

async fn update(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Form(fields): Form<Vec<(String, String)>>,
) -> PageResult {
    let input = input_from(fields);
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    drop(db);
    submit(&state, letter.contract_id, letter.kind, input, Some(id)).await
}

/// Formularfelder als Eingaben, die Zeilen der Komponenten und Stufen als Listen
fn input_from(fields: Vec<(String, String)>) -> Input {
    let (components, fields) = components::from_fields(fields);
    let (steps, fields) = steps::from_fields(fields);
    let (deductions, fields) = deposit::from_fields(fields);
    let map = fields
        .into_iter()
        .filter(|(key, _)| !["komponenten", "stufen", "kaution_abzuege"].contains(&key.as_str()))
        .map(|(key, value)| (key, serde_json::Value::String(value)))
        .collect();
    let mut input: Input =
        serde_json::from_value(serde_json::Value::Object(map)).unwrap_or_default();
    input.komponenten = components;
    input.stufen = steps;
    input.kaution_abzuege = deductions;
    input
}

/// Prüft das Formular und erzeugt bei „Erzeugen“ ohne Fehler das Schreiben
async fn submit(
    state: &Shared,
    contract_id: i32,
    kind: Kind,
    input: Input,
    letter_id: Option<i32>,
) -> PageResult {
    let mut input = input;
    input.normalize_dates();
    let db = state.db().await?;
    let mut contract = load_contract(&**db, contract_id).await?;
    contract.letter_id = letter_id;
    let sender = contract::sender(&**db).await?;
    drop(db);
    components::fill_names(&mut input.komponenten, &contract.unit_parts);
    input.follow_tone(&contract);
    let sender_ok = sender.is_complete();
    // Neue Schreiben nur in einer Art, die zur Vertragsart passt
    if letter_id.is_none()
        && !kind.allowed(contract.history.kind_at(contract.today.first_of_month()))
    {
        return Ok(Redirect::to(&format!("{BASE}/neu?vertrag={contract_id}")).into_response());
    }
    // Vergleichswohnung aus dem eigenen Bestand übernehmen
    if let Some(unit) = input.aktion.strip_prefix("wohnung:").map(str::to_owned) {
        let mut input = input;
        if let Some(own) = contract
            .comparables
            .iter()
            .find(|own| own.unit_id.to_string() == unit)
            && !input.wohnungen.lines().any(|line| line.trim() == own.line)
        {
            let mut text = input.wohnungen.trim_end().to_owned();
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&own.line);
            input.wohnungen = text;
            input.begruendung = "wohnungen".into();
        }
        return form_page(kind, &contract, input, None, letter_id, sender_ok);
    }
    // Neu berechnen nach geändertem Monat oder Zugang (htmx), ohne Prüfung. Ebenso Zeilen
    // hinzufügen und entfernen ohne JavaScript.
    if ["vorschau", components::ADD, steps::ADD, deposit::ADD].contains(&input.aktion.as_str())
        || input.aktion.starts_with(components::REMOVE)
        || input.aktion.starts_with(deposit::REMOVE)
        || input.aktion.starts_with(steps::REMOVE)
    {
        return form_page(kind, &contract, input, None, letter_id, sender_ok);
    }
    if input.aktion != "erzeugen" {
        let mut outcome = form::evaluate(kind, &input, &contract, &sender);
        outcome
            .warnings
            .extend(formal_templates(state, kind, &input));
        return form_page(kind, &contract, input, Some(outcome), letter_id, sender_ok);
    }
    match produce(state, &contract, &sender, kind, &input, letter_id, false).await? {
        Ok((id, mut notice)) => {
            for message in formal_templates(state, kind, &input) {
                notice.push_str(&format!(" {message}"));
            }
            Ok(redirect_with(&format!("{BASE}/{id}"), &notice))
        }
        Err(outcome) => form_page(kind, &contract, input, Some(outcome), letter_id, sender_ok),
    }
}

/// Eigene Vorlagen, die ein persönliches Schreiben trotzdem mit „Sie“ schreiben
fn formal_templates(state: &Shared, kind: Kind, input: &Input) -> Vec<String> {
    if !input.tone().is_personal() {
        return Vec::new();
    }
    let frame = if input.language() == "en" {
        "rahmen.en.tex"
    } else {
        "rahmen.tex"
    };
    let template = kind.template_in(input.language());
    state.templates.formal_only(&[&template, frame])
}

/// Bis dann soll ein Schreiben beim Mieter sein: bei Index und Vergleichsmiete der Zugang,
/// bei einer Staffel ein Monat vor der Stufe, bei Vereinbarungen und freien Schreiben keine Frist
fn send_by(kind: Kind, input: &Input, effective: Date) -> Option<Date> {
    match kind {
        Kind::Index | Kind::Comparable | Kind::Modernization => Date::parse(&input.zugang),
        Kind::Graduated => Some(effective.add_months(-1)),
        Kind::GraduatedAgreement
        | Kind::IndexAgreement
        | Kind::Free
        | Kind::Reminder
        | Kind::Deposit => None,
    }
}

/// Prüft die Eingaben, baut das PDF und speichert das Schreiben, neu oder als neue Fassung von
/// `letter_id`. Ok(Err(…)): Fehler in den Eingaben, die Meldungen stehen im Ergebnis.
pub(crate) async fn produce(
    state: &Shared,
    contract: &Contract,
    sender: &Sender,
    kind: Kind,
    input: &Input,
    letter_id: Option<i32>,
    automatic: bool,
) -> Result<Result<(i32, String), Outcome>, AppError> {
    let mut outcome = form::evaluate(kind, input, contract, sender);
    let Some(draft) = outcome.draft.take() else {
        return Ok(Err(outcome));
    };
    let template = kind.template_in(input.language());
    let tex = match state.templates.render(&template, &draft.context, None) {
        Ok(tex) => tex,
        Err(error) => {
            outcome.errors.push(format!("Vorlage {template}: {error}"));
            return Ok(Err(outcome));
        }
    };
    if let Some(message) = form::missing_explanation(&template, &draft.context, &tex) {
        outcome.errors.push(message);
        return Ok(Err(outcome));
    }
    let pdf = match state.builder.build(&tex).await {
        Ok(pdf) => pdf,
        Err(error) => {
            outcome.errors.push(error.to_string());
            return Ok(Err(outcome));
        }
    };

    let mut db = state.db().await?;
    let inputs = serde_json::to_value(Input {
        vorauszahlung_neu: if draft.prepayment_changed {
            "ja".into()
        } else {
            String::new()
        },
        ..input.clone()
    })?;
    // Die Stufe einer Staffelmiete steht schon in der Eingangskontrolle, die Erinnerung trägt
    // nichts ein
    let record = input.record() && kind.records();
    let send_by = send_by(kind, input, draft.effective).map(Date::iso);
    let tx = db.transaction().await?;
    let params = (
        kind.code(),
        &contract.tenant,
        &contract.unit,
        &contract.property,
        draft.date.iso(),
        draft.effective.iso(),
    );
    let (id, old_file) = match letter_id {
        None => {
            let row = tx
                .query_one(
                    "INSERT INTO rent_letters.letters (contract_id, kind, tenant, unit, property,
                         letter_date, effective_month, old_base, new_base, prepayment, inputs,
                         note, recorded, file, automatic, send_by)
                     VALUES ($1, $2, $3, $4, $5, $6::text::date, $7::text::date,
                             $8::bigint / 100.0, $9::bigint / 100.0, $10::bigint / 100.0, $11,
                             $12, $13, '', $14, $15::text::date)
                     RETURNING id",
                    &[
                        &contract.id,
                        &params.0,
                        params.1,
                        params.2,
                        params.3,
                        &params.4,
                        &params.5,
                        &draft.old_base,
                        &draft.new_base,
                        &draft.prepayment,
                        &inputs,
                        &draft.note,
                        &record,
                        &automatic,
                        &send_by,
                    ],
                )
                .await?;
            (row.get::<_, i32>(0), None)
        }
        Some(id) => {
            let row = tx
                .query_one(
                    "UPDATE rent_letters.letters l SET kind = $2, tenant = $3, unit = $4,
                         property = $5, letter_date = $6::text::date,
                         effective_month = $7::text::date, old_base = $8::bigint / 100.0,
                         new_base = $9::bigint / 100.0, prepayment = $10::bigint / 100.0,
                         inputs = $11, note = $12, recorded = $13, send_by = $14::text::date,
                         dropped_at = NULL, updated_at = now()
                     FROM rent_letters.letters o WHERE l.id = $1 AND o.id = l.id
                     RETURNING o.file",
                    &[
                        &id,
                        &params.0,
                        params.1,
                        params.2,
                        params.3,
                        &params.4,
                        &params.5,
                        &draft.old_base,
                        &draft.new_base,
                        &draft.prepayment,
                        &inputs,
                        &draft.note,
                        &record,
                        &send_by,
                    ],
                )
                .await?;
            (id, Some(row.get::<_, String>(0)))
        }
    };
    let file = store::name(
        web::FOLDER,
        id,
        &draft.date.iso(),
        kind.label(),
        &contract.tenant,
    );
    tx.execute(
        "UPDATE rent_letters.letters SET file = $2 WHERE id = $1",
        &[&id, &file],
    )
    .await?;
    let entries = draft.entries(kind, input, &contract.history);
    if record && let Err(message) = record_entries(&*tx, contract.id, &entries).await? {
        drop(tx);
        outcome.errors.push(message);
        return Ok(Err(outcome));
    }
    if kind == Kind::Deposit {
        deposit::record(&*tx, contract.id, id, draft.date, input).await?;
    }
    // Am Entwurf im Postfach hängt noch das alte PDF
    mail::discard_letter(&*tx, id).await?;
    // Der Aufgaben-Service legt daraus die Aufgabe zum Verschicken an
    tx.batch_execute("NOTIFY rent_letters_changed").await?;
    state.files.save(&file, &tex, &pdf).await?;
    tx.commit().await?;
    crate::due::refresh_logged(state).await;
    if let Some(old) = old_file.filter(|old| *old != file && !old.is_empty())
        && let Err(error) = state.files.delete(&old).await
    {
        eprintln!("Alte Dateien {old} nicht gelöscht: {error:#}");
    }
    let notice = if record {
        format!("Schreiben erzeugt. {}", entries.describe())
    } else {
        "Schreiben erzeugt.".to_owned()
    };
    Ok(Ok((id, notice)))
}

const NO_WRITE: &str = "Die Eingangskontrolle nimmt noch keine Sollmieten und Vertragsarten von \
    hier an (Rolle rent_check_amounts_writer). Den Stack in Portainer aktualisieren, damit db-init \
    sie einrichtet, oder ohne „In der Eingangskontrolle hinterlegen“ erzeugen.";

/// Trägt Sollmieten mit ihrer Aufteilung und die Vertragsart in die Eingangskontrolle ein.
/// Eine vorhandene Sollmiete im selben Monat bekommt die neue Kaltmiete. Ihr Vermerk bleibt,
/// ihre Vorauszahlung auch, wenn die Vereinbarung sie nicht ändert. Was dort keinen Platz hat
/// (siehe rent.rs), steht im Vermerk und in rent_letters.compositions. Fehlt das Recht dazu, kommt eine Meldung statt eines Fehlers.
async fn record_entries(
    db: &impl GenericClient,
    contract_id: i32,
    entries: &Entries,
) -> Result<Result<(), String>, AppError> {
    match write_entries(db, contract_id, entries).await {
        Ok(()) => Ok(Ok(())),
        Err(error) if is_missing_access(&error) => Ok(Err(NO_WRITE.into())),
        Err(error) => Err(error.into()),
    }
}

async fn write_entries(
    db: &impl GenericClient,
    contract_id: i32,
    entries: &Entries,
) -> Result<(), tokio_postgres::Error> {
    for amount in &entries.amounts {
        let from = amount.from.iso();
        let composition = rent::note(&amount.parts, &amount.charges);
        let row = db
            .query_one(
                "INSERT INTO rent_check.amounts AS a
                 (contract_id, valid_from, base_rent, prepayment, reason, note)
             VALUES ($1, $2::text::date, $3::bigint / 100.0, $4::bigint / 100.0, $5,
                     trim($6::text || ' ' || $7::text))
             ON CONFLICT (contract_id, valid_from) DO UPDATE
             SET base_rent = excluded.base_rent, reason = excluded.reason,
                 prepayment = CASE WHEN $8::bool THEN excluded.prepayment ELSE a.prepayment END,
                 note = trim(regexp_replace(coalesce(nullif(a.note, ''), $6::text),
                                            '\\s*\\[Zusammensetzung: [^]]*\\]', '', 'g')
                             || ' ' || $7::text)
             RETURNING round(prepayment * 100)::bigint",
                &[
                    &contract_id,
                    &from,
                    &amount.base,
                    &amount.prepayment,
                    &entries.reason,
                    &entries.note,
                    &composition,
                    &amount.replace_prepayment,
                ],
            )
            .await?;
        if amount.parts.is_empty() && amount.charges.is_empty() && !amount.replace_parts {
            continue;
        }
        db.execute(
            "INSERT INTO rent_letters.compositions
                 (contract_id, valid_from, base_rent, prepayment, items)
             VALUES ($1, $2::text::date, $3::bigint / 100.0, $4::bigint / 100.0, $5)
             ON CONFLICT (contract_id, valid_from) DO UPDATE
             SET base_rent = excluded.base_rent, prepayment = excluded.prepayment,
                 items = excluded.items",
            &[
                &contract_id,
                &from,
                &amount.base,
                &row.get::<_, i64>(0),
                &rent::items(&amount.parts, &amount.charges),
            ],
        )
        .await?;
        if amount.parts.is_empty() && !amount.replace_parts {
            continue;
        }
        db.execute(
            "DELETE FROM rent_check.amount_parts WHERE contract_id = $1 AND valid_from = $2::text::date",
            &[&contract_id, &from],
        )
        .await?;
        for part in &amount.parts {
            // Frei benannte Teile gehören dort zur Wohnung
            let Some(id) = part.id else {
                continue;
            };
            db.execute(
                "INSERT INTO rent_check.amount_parts (contract_id, valid_from, part_id, rent)
                 VALUES ($1, $2::text::date, $3, $4::bigint / 100.0)",
                &[&contract_id, &from, &id, &part.rent],
            )
            .await?;
        }
    }
    // Indexmonat: Die Spalte gibt es erst ab rent-check 0.11. Fehlt sie, bleibt er weg, statt
    // dass das Hinterlegen scheitert.
    let index_months: Vec<(Date, Date)> = entries
        .amounts
        .iter()
        .filter_map(|amount| Some((amount.from, amount.index_month?)))
        .collect();
    if (!index_months.is_empty() || entries.index_base.is_some()) && has_index_month(db).await? {
        for (from, month) in &index_months {
            db.execute(
                "UPDATE rent_check.amounts SET index_month = $3::text::date
                 WHERE contract_id = $1 AND valid_from = $2::text::date",
                &[&contract_id, &from.iso(), &month.iso()],
            )
            .await?;
        }
        // Indexvereinbarung: die Sollmiete, die zu Beginn gilt, beruht auf dem Ausgangswert
        if let (Some(month), Some(term)) = (entries.index_base, &entries.term) {
            db.execute(
                "UPDATE rent_check.amounts SET index_month = $3::text::date
                 WHERE contract_id = $1
                   AND valid_from = (SELECT max(valid_from) FROM rent_check.amounts
                                     WHERE contract_id = $1 AND valid_from <= $2::text::date)",
                &[&contract_id, &term.from.iso(), &month.iso()],
            )
            .await?;
        }
    }
    if let Some(term) = &entries.term {
        db.execute(
            "INSERT INTO rent_check.terms AS t
                 (contract_id, valid_from, valid_until, kind, agreed_on, note)
             VALUES ($1, $2::text::date, $3::text::date, $4, $5::text::date, $6)
             ON CONFLICT (contract_id, valid_from) DO UPDATE
             SET valid_until = excluded.valid_until, kind = excluded.kind,
                 agreed_on = excluded.agreed_on,
                 note = coalesce(nullif(t.note, ''), excluded.note)",
            &[
                &contract_id,
                &term.from.iso(),
                &term.until.map(crate::date::Date::iso),
                &term.kind,
                &term.agreed_on.iso(),
                &entries.note,
            ],
        )
        .await?;
    }
    Ok(())
}

/// Gibt es die Spalte rent_check.amounts.index_month schon?
async fn has_index_month(db: &impl GenericClient) -> Result<bool, tokio_postgres::Error> {
    Ok(db
        .query_one(
            "SELECT EXISTS (SELECT FROM pg_attribute
                            WHERE attrelid = to_regclass('rent_check.amounts')
                              AND attname = 'index_month' AND NOT attisdropped)",
            &[],
        )
        .await?
        .get(0))
}

// Ein Schreiben

#[derive(Template)]
#[template(path = "letter.html")]
struct LetterPage {
    nav: &'static str,
    errors: Vec<String>,
    notice: String,
    id: i32,
    contract_id: i32,
    label: &'static str,
    art: &'static str,
    tenant: String,
    unit: String,
    property: String,
    date: String,
    effective: String,
    old: String,
    new: String,
    /// Mit Vorzeichen
    increase: String,
    prepayment: String,
    total: String,
    recorded: bool,
    /// Neue Miete noch zu hinterlegen
    pending: bool,
    /// Nicht weiterverfolgt seit, sonst leer
    dropped_on: String,
    /// Heute, JJJJ-MM-TT: Vorgabe für „Verschickt am“
    today: String,
    note: String,
    created: String,
    updated: String,
    file: String,
    has_pdf: bool,
    has_tex: bool,
    /// Vereinbarung statt Anpassung
    agreement: bool,
    /// Stufen einer Staffelvereinbarung: Monat, Kaltmiete
    steps: Vec<(String, String)>,
    /// Freies Schreiben: ohne Miete und ohne Eingangskontrolle
    free: bool,
    subject: String,
    status: MailStatus,
    /// Rolle mail_client vorhanden
    mail_ready: bool,
    /// Hinweis zum Mailversand, z. B. Postfach nicht eingerichtet
    mail_notice: &'static str,
}

/// Stand des Versands auf der Seite des Schreibens, lädt sich neu, solange eine Mail wartet
struct MailStatus {
    id: i32,
    mail: Summary,
    /// „per Mail verschickt am … an …“, leer = nicht verschickt
    sent_text: String,
    /// „12.01.2027“, leer = nicht auf anderem Weg verschickt
    posted_on: String,
    /// Verschickt, und die neue Miete gilt ohne Zustimmung: gleich hier hinterlegen.
    /// „812,30 € kalt ab 01.03.2027“, sonst leer
    offer: String,
}

#[derive(Template)]
#[template(path = "mail_status_part.html")]
struct MailStatusPart {
    status: MailStatus,
}

async fn mail_status_of(db: &impl GenericClient, letter: &Letter) -> Result<MailStatus, AppError> {
    let mail = mail::summaries(db, Some(letter.id))
        .await?
        .remove(&letter.id)
        .unwrap_or_default();
    let sent_text = if mail.is_sent() {
        mail.sent_text()
    } else if mail.history.is_empty() && !letter.mailed_on.is_empty() {
        // Ohne Rolle mail_client der zuletzt abgeglichene Stand
        format!(
            "per Mail verschickt am {} an {}",
            letter.mailed_on, letter.mailed_to
        )
    } else {
        String::new()
    };
    // Kam eine Mail zurück, hat es noch nicht jeder Mieter
    let sent = letter.posted_on.is_some() || !sent_text.is_empty() && !mail.is_returned();
    let offer = if sent
        && letter.is_pending()
        && matches!(letter.kind, Kind::Index | Kind::Modernization)
    {
        format!("{} kalt ab {}", euro(letter.new_base), letter.effective)
    } else {
        String::new()
    };
    Ok(MailStatus {
        id: letter.id,
        mail,
        sent_text,
        posted_on: letter.posted_on.map(|d| d.to_string()).unwrap_or_default(),
        offer,
    })
}

async fn letter_page(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Query(query): Query<NoticeQuery>,
) -> PageResult {
    letter_view(&state, id, query.hinweis, Vec::new()).await
}

/// Nur der Stand des Versands, für das Nachladen per htmx
async fn mail_status(State(state): State<Shared>, Path(id): Path<i32>) -> PageResult {
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    render(&MailStatusPart {
        status: mail_status_of(&**db, &letter).await?,
    })
}

/// Vorbelegte Empfänger, Adresse und Name: Mieter mit Adresse aus lease-contracts, sonst die
/// Adressen des letzten Versands an dieses Mietverhältnis
async fn default_recipients(
    db: &impl GenericClient,
    letter: &Letter,
) -> Result<Vec<(String, String)>, AppError> {
    let emails = contract::emails(db, letter.contract_id).await?;
    if !emails.is_empty() {
        return Ok(emails);
    }
    let last: Option<String> = db
        .query_opt(
            "SELECT mailed_to FROM rent_letters.letters
             WHERE contract_id = $1 AND mailed_at IS NOT NULL
             ORDER BY mailed_at DESC LIMIT 1",
            &[&letter.contract_id],
        )
        .await?
        .map(|row| row.get(0));
    let last = last.unwrap_or_default();
    let addresses = last.split(", ").filter(|address| !address.is_empty());
    Ok(addresses
        .map(|address| (address.to_owned(), String::new()))
        .collect())
}

async fn letter_view(
    state: &Shared,
    id: i32,
    notice: String,
    mut errors: Vec<String>,
) -> PageResult {
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    let has_pdf = state.files.exists(&letter.file, "pdf").await;
    let has_tex = state.files.exists(&letter.file, "tex").await;
    if !has_pdf {
        errors.push(format!(
            "Die Datei {}.pdf fehlt im Datenverzeichnis. „Bearbeiten“ und „Erzeugen“ legt sie neu an.",
            letter.file
        ));
    }
    let access = mail::access(&**db).await?;
    let mail_ready = matches!(access, mail::Access::Ready { .. });
    let mail_notice = match access {
        mail::Access::Missing => mail::NO_MAIL,
        mail::Access::Ready { configured: false } => mail::NOT_CONFIGURED,
        mail::Access::Ready { configured: true } => "",
    };
    let status = mail_status_of(&**db, &letter).await?;
    let today = contract::today(&**db).await?;
    let pending = letter.is_pending();
    render(&LetterPage {
        nav: "objekte",
        errors,
        notice,
        status,
        mail_ready,
        mail_notice,
        id,
        contract_id: letter.contract_id,
        label: letter.kind.label(),
        art: letter.kind.slug(),
        tenant: letter.tenant,
        unit: letter.unit,
        property: letter.property,
        date: letter.date.to_string(),
        effective: letter.effective.to_string(),
        old: euro(letter.old_base),
        new: euro(letter.new_base),
        increase: signed(letter.new_base - letter.old_base),
        prepayment: euro(letter.prepayment),
        total: euro(letter.new_base + letter.prepayment),
        recorded: letter.recorded,
        pending,
        dropped_on: letter.dropped_on.map(|d| d.to_string()).unwrap_or_default(),
        today: today.iso(),
        note: letter.note,
        created: letter.created,
        updated: letter.updated,
        agreement: letter.kind.is_agreement(),
        free: !letter.kind.has_rent(),
        subject: subject(letter.kind, &letter.inputs),
        steps: steps::parse(&letter.inputs.stufen)
            .unwrap_or_default()
            .into_iter()
            .filter(|_| letter.kind == Kind::GraduatedAgreement)
            .map(|(month, rent)| (month.short_month(), euro(rent)))
            .collect(),
        file: letter.file,
        has_pdf,
        has_tex,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileQuery {
    download: Option<String>,
}

async fn file_response(
    state: &Shared,
    id: i32,
    extension: &str,
    content_type: &'static str,
    download: bool,
) -> PageResult {
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    let content = state
        .files
        .read(&letter.file, extension)
        .await?
        .ok_or(AppError::NotFound)?;
    let name = letter.file.rsplit('/').next().unwrap_or("schreiben");
    let disposition = format!(
        "{}; filename=\"{name}.{extension}\"",
        if download { "attachment" } else { "inline" }
    );
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
            // Der PDF-Viewer des Browsers braucht mehr als die strenge Vorgabe der Seiten
            (
                header::CONTENT_SECURITY_POLICY,
                "frame-ancestors 'none'".to_owned(),
            ),
        ],
        content,
    )
        .into_response())
}

/// Dateiname des PDF im Anhang, wie beim Herunterladen
fn attachment_name(file: &str) -> String {
    format!("{}.pdf", file.rsplit('/').next().unwrap_or("schreiben"))
}

/// „Mail ansehen und senden …“: legt den Entwurf mit dem PDF im Postfach an und öffnet ihn dort.
/// Als verschickt gilt das Schreiben erst, wenn mail ihn verschickt hat.
async fn draft_mail(State(state): State<Shared>, Path(id): Path<i32>) -> PageResult {
    let mut db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    let pdf = state.files.read(&letter.file, "pdf").await?;
    let missing = matches!(mail::access(&**db).await?, mail::Access::Missing);
    let problem = match &pdf {
        _ if missing => mail::NO_MAIL.to_owned(),
        // Dass die Datei fehlt, steht schon auf der Seite
        None => "Ohne das PDF gibt es keine Mail.".to_owned(),
        Some(data) if data.len() > mail::PDF_LIMIT => format!(
            "Das PDF ist mit {} MB zu groß für eine Mail.",
            data.len().div_ceil(1024 * 1024)
        ),
        Some(_) => String::new(),
    };
    if !problem.is_empty() {
        drop(db);
        return letter_view(&state, id, String::new(), vec![problem]).await;
    }
    let sender = contract::sender(&**db).await?;
    let to = default_recipients(&**db, &letter).await?;
    let href = mail::draft_letter(
        &mut db,
        id,
        &to,
        &mail::text(&letter, &sender),
        (
            &attachment_name(&letter.file),
            pdf.as_deref().unwrap_or_default(),
        ),
        &format!("{BASE}/{id}"),
    )
    .await?;
    Ok(Redirect::to(&href).into_response())
}

async fn pdf(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Query(query): Query<FileQuery>,
) -> PageResult {
    file_response(
        &state,
        id,
        "pdf",
        "application/pdf",
        query.download.is_some(),
    )
    .await
}

async fn tex(State(state): State<Shared>, Path(id): Path<i32>) -> PageResult {
    file_response(&state, id, "tex", "application/x-tex; charset=utf-8", true).await
}

async fn record(State(state): State<Shared>, Path(id): Path<i32>) -> PageResult {
    let mut db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    if !letter.kind.records() {
        return Ok(Redirect::to(&format!("{BASE}/{id}")).into_response());
    }
    let draft = Draft {
        date: letter.date,
        effective: letter.effective,
        old_base: letter.old_base,
        new_base: letter.new_base,
        prepayment: letter.prepayment,
        prepayment_changed: letter.inputs.vorauszahlung_neu == "ja",
        note: letter.note.clone(),
        context: serde_json::Value::Null,
    };
    let contract = load_contract(&**db, letter.contract_id).await?;
    let entries = draft.entries(letter.kind, &letter.inputs, &contract.history);
    let tx = db.transaction().await?;
    let path = format!("{BASE}/{id}");
    if let Err(message) = record_entries(&*tx, letter.contract_id, &entries).await? {
        return Ok(redirect_with(&path, &message));
    }
    tx.execute(
        "UPDATE rent_letters.letters SET recorded = true, dropped_at = NULL WHERE id = $1",
        &[&id],
    )
    .await?;
    tx.commit().await?;
    drop(db);
    changed(&state).await?;
    Ok(redirect_with(&path, &entries.describe()))
}

/// Nach einer Änderung am Stand eines Schreibens: Anstehendes neu berechnen, tasks anstoßen
async fn changed(state: &Shared) -> Result<(), AppError> {
    crate::due::refresh_logged(state).await;
    state
        .db()
        .await?
        .batch_execute("NOTIFY rent_letters_changed")
        .await?;
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PostedForm {
    /// JJJJ-MM-TT, leer = doch nicht verschickt
    datum: String,
}

/// „Verschickt am“: mit der Post oder persönlich übergeben
async fn mark_posted(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Form(form): Form<PostedForm>,
) -> PageResult {
    let path = format!("{BASE}/{id}");
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    let text = form.datum.trim();
    let date = if text.is_empty() {
        None
    } else {
        let today = contract::today(&**db).await?;
        match Date::parse(text) {
            Some(date) if date <= today => Some(date),
            _ => {
                return Ok(redirect_with(
                    &path,
                    "Verschickt am: bitte ein Datum bis heute angeben.",
                ));
            }
        }
    };
    db.execute(
        "UPDATE rent_letters.letters SET posted_on = $2::text::date WHERE id = $1",
        &[&id, &date.map(Date::iso)],
    )
    .await?;
    drop(db);
    changed(&state).await?;
    let notice = match date {
        None => "Das Schreiben gilt nicht mehr als verschickt.".into(),
        Some(date) if letter.is_pending() => {
            format!("Verschickt am {date} vermerkt. Als Nächstes die neue Miete hinterlegen.")
        }
        Some(date) => format!("Verschickt am {date} vermerkt."),
    };
    Ok(redirect_with(&path, &notice))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GiveUpForm {
    /// „nein“ nimmt das Schreiben wieder auf
    aufgeben: String,
}

/// „Nicht weiterverfolgen“: abgelehnt oder aufgegeben. Das Schreiben hält spätere nicht mehr auf.
async fn give_up(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Form(form): Form<GiveUpForm>,
) -> PageResult {
    let path = format!("{BASE}/{id}");
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    if !letter.kind.records() || letter.recorded {
        return Ok(Redirect::to(&path).into_response());
    }
    let drop_it = form.aufgeben != "nein";
    db.execute(
        "UPDATE rent_letters.letters SET dropped_at = CASE WHEN $2 THEN now() END WHERE id = $1",
        &[&id, &drop_it],
    )
    .await?;
    drop(db);
    changed(&state).await?;
    Ok(redirect_with(
        &path,
        match (drop_it, letter.kind) {
            (true, Kind::Index | Kind::Comparable) => {
                "Wird nicht weiterverfolgt. Die nächste Anpassung steht ein Jahr später an."
            }
            (true, _) => "Wird nicht weiterverfolgt.",
            (false, _) => "Wieder aufgenommen.",
        },
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ConfirmForm {
    bestaetigt: String,
}

async fn delete(
    State(state): State<Shared>,
    Path(id): Path<i32>,
    Form(form): Form<ConfirmForm>,
) -> PageResult {
    if form.bestaetigt != "ja" {
        return Ok(redirect_with(
            &format!("{BASE}/{id}"),
            "Zum Löschen bitte das Häkchen setzen.",
        ));
    }
    let db = state.db().await?;
    let letter = load_letter(&**db, id).await?;
    if letter.kind == Kind::Deposit {
        deposit::forget(&**db, id).await?;
    }
    db.execute("DELETE FROM rent_letters.letters WHERE id = $1", &[&id])
        .await?;
    mail::discard_letter(&**db, id).await?;
    db.batch_execute("NOTIFY rent_letters_changed").await?;
    drop(db);
    crate::due::refresh_logged(&state).await;
    state.files.delete(&letter.file).await?;
    Ok(redirect_with(
        &format!("{BASE}/"),
        "Schreiben und Dateien gelöscht. Eine hinterlegte Sollmiete bleibt in der Eingangskontrolle.",
    ))
}

// Absender

#[derive(Deserialize, Default)]
#[serde(default)]
struct SenderForm {
    name: String,
    strasse: String,
    plz: String,
    ort: String,
    telefon: String,
    email: String,
    iban: String,
    bank: String,
    unterschrift: String,
    mehrere: String,
    mietrecht_ab: String,
    zurueck: String,
}

/// Beschluss des Bundestags zu Mietrecht II, danach erst kann es gelten
const REFORM_PASSED: &str = "2026-12-17";

#[derive(Template)]
#[template(path = "sender.html")]
struct SenderPage {
    nav: &'static str,
    errors: Vec<String>,
    notice: String,
    sender: Sender,
    /// Seit wann Mietrecht II gilt
    reform: String,
    back: String,
}

async fn sender_page(State(state): State<Shared>, Query(query): Query<NoticeQuery>) -> PageResult {
    let db = state.db().await?;
    let sender = contract::sender(&**db).await?;
    let reform = contract::reform(&**db).await?;
    render(&SenderPage {
        nav: "objekte",
        errors: Vec::new(),
        notice: query.hinweis,
        sender,
        reform: reform.map(Date::iso).unwrap_or_default(),
        back: back_path(&query.zurueck).unwrap_or_default(),
    })
}

async fn save_sender(State(state): State<Shared>, Form(form): Form<SenderForm>) -> PageResult {
    let clean =
        |value: &str, limit: usize| -> String { value.trim().chars().take(limit).collect() };
    let sender = Sender {
        name: clean(&form.name, 200),
        street: clean(&form.strasse, 200),
        postal_code: clean(&form.plz, 20),
        city: clean(&form.ort, 100),
        phone: clean(&form.telefon, 50),
        email: clean(&form.email, 200),
        iban: clean(&form.iban, 50),
        bank: clean(&form.bank, 100),
        signature: form
            .unterschrift
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(4)
            .collect::<Vec<_>>()
            .join("\n"),
        plural: form.mehrere == "ja",
    };
    let mut errors = Vec::new();
    if !sender.is_complete() {
        errors.push("Name, Straße, PLZ und Ort werden für den Briefkopf gebraucht.".into());
    }
    let reform = Date::parse(&form.mietrecht_ab);
    if reform.is_none() && !form.mietrecht_ab.trim().is_empty() {
        errors.push(format!(
            "Mietrecht II: „{}“ ist kein gültiges Datum (TT.MM.JJJJ).",
            form.mietrecht_ab.trim()
        ));
    }
    if reform.is_some_and(|since| since.iso().as_str() <= REFORM_PASSED) {
        errors.push(
            "Mietrecht II: Der Bundestag hat das Gesetz erst am 17.12.2026 beschlossen, es gilt ab \
             dem Tag nach der Verkündung im Bundesgesetzblatt."
                .into(),
        );
    }
    if !errors.is_empty() {
        return render(&SenderPage {
            nav: "objekte",
            errors,
            notice: String::new(),
            sender,
            reform: form.mietrecht_ab,
            back: back_path(&form.zurueck).unwrap_or_default(),
        });
    }
    let db = state.db().await?;
    db.execute(
        "INSERT INTO rent_letters.sender AS s (id, name, street, postal_code, city, phone, email,
             iban, bank, signature, plural)
         VALUES (true, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (id) DO UPDATE SET name = $1, street = $2, postal_code = $3, city = $4,
             phone = $5, email = $6, iban = $7, bank = $8, signature = $9, plural = $10",
        &[
            &sender.name,
            &sender.street,
            &sender.postal_code,
            &sender.city,
            &sender.phone,
            &sender.email,
            &sender.iban,
            &sender.bank,
            &sender.signature,
            &sender.plural,
        ],
    )
    .await?;
    db.execute(
        "UPDATE rent_letters.settings SET tenancy_reform = $1::text::date",
        &[&reform.map(Date::iso)],
    )
    .await?;
    if let Some(back) = back_path(&form.zurueck) {
        return Ok(Redirect::to(&back).into_response());
    }
    Ok(redirect_with(
        &format!("{BASE}/absender"),
        "Absender gespeichert.",
    ))
}

// Vorlagen

struct TemplateRow {
    name: &'static str,
    description: &'static str,
    custom: bool,
}

#[derive(Template)]
#[template(path = "templates.html")]
struct TemplatesPage {
    nav: &'static str,
    errors: Vec<String>,
    notice: String,
    templates: Vec<TemplateRow>,
    dir: String,
}

fn templates_view(state: &Shared, errors: Vec<String>, notice: String) -> PageResult {
    render(&TemplatesPage {
        nav: "objekte",
        errors,
        notice,
        templates: TEMPLATES
            .iter()
            .map(|template| TemplateRow {
                name: template.name,
                description: template.description,
                custom: state.templates.is_custom(template.name),
            })
            .collect(),
        dir: state.templates.dir().display().to_string(),
    })
}

async fn templates_page(
    State(state): State<Shared>,
    Query(query): Query<NoticeQuery>,
) -> PageResult {
    templates_view(&state, Vec::new(), query.hinweis)
}

async fn template_download(State(state): State<Shared>, Path(name): Path<String>) -> PageResult {
    let source = state.templates.source(&name).ok_or(AppError::NotFound)?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/x-tex; charset=utf-8".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        source,
    )
        .into_response())
}

/// Speichert eine eigene Vorlage, wenn alle Schreiben damit Beispieldaten fehlerfrei bauen
async fn template_upload(
    State(state): State<Shared>,
    Path(name): Path<String>,
    mut multipart: Multipart,
) -> PageResult {
    let path = state
        .templates
        .custom_path(&name)
        .ok_or(AppError::NotFound)?;
    let mut source = None;
    while let Some(field) = multipart.next_field().await? {
        if field.name() == Some("datei") {
            source = Some(field.bytes().await?);
        }
    }
    let error = |message: String| templates_view(&state, vec![message], String::new());
    let Some(bytes) = source.filter(|bytes| !bytes.is_empty()) else {
        return error("Bitte eine Datei auswählen.".into());
    };
    if bytes.len() > TEMPLATE_LIMIT {
        return error(format!("{name}: Die Datei ist größer als 256 KB."));
    }
    let Ok(text) = String::from_utf8(bytes.to_vec()) else {
        return error(format!("{name}: Die Datei ist nicht in UTF-8 gespeichert."));
    };
    let text = text
        .strip_prefix('\u{feff}')
        .unwrap_or(&text)
        .replace("\r\n", "\n");

    // Englische Vorlagen heißen *.en.tex und werden mit englischen Beispieldaten geprüft
    let language = if name.ends_with(".en.tex") {
        "en"
    } else {
        "de"
    };
    for kind in Kind::ALL {
        let template = kind.template_in(language);
        if !name.starts_with("rahmen.") && name != template {
            continue;
        }
        for (mut input, contract) in form::sample::cases(kind) {
            input.sprache = language.into();
            // Die persönliche Fassung nur auf Fehler in der Vorlage prüfen, das PDF der formellen
            for tone in [Tone::Single, Tone::Several] {
                input.ansprache = tone.code().into();
                let outcome = form::evaluate(kind, &input, &contract, &form::sample::sender());
                let Some(draft) = outcome.draft else {
                    continue;
                };
                let replaced = Some((name.as_str(), text.as_str()));
                if let Err(message) = state.templates.render(&template, &draft.context, replaced) {
                    return error(format!("{name}: {message}"));
                }
            }
            input.ansprache = Tone::Formal.code().into();
            let outcome = form::evaluate(kind, &input, &contract, &form::sample::sender());
            let draft = outcome
                .draft
                .ok_or_else(|| anyhow::anyhow!("Beispieldaten {kind:?} ungültig"))?;
            let tex = match state
                .templates
                .render(&template, &draft.context, Some((&name, &text)))
            {
                Ok(tex) => tex,
                Err(message) => return error(format!("{name}: {message}")),
            };
            if let Some(message) = form::missing_explanation(&template, &draft.context, &tex) {
                return error(message);
            }
            match state.builder.build(&tex).await {
                Ok(_) => {}
                Err(BuildError::Latex(log)) => {
                    return error(format!(
                        "{name} ergibt mit Beispieldaten für die {} kein PDF:\n{log}",
                        kind.label()
                    ));
                }
                Err(other) => return error(other.to_string()),
            }
        }
    }
    let partial = path.with_extension("tex.neu");
    tokio::fs::write(&partial, text.as_bytes()).await?;
    tokio::fs::rename(&partial, &path).await?;
    Ok(redirect_with(
        &format!("{BASE}/vorlagen"),
        &format!("{name} gespeichert. Neue Schreiben verwenden die eigene Vorlage."),
    ))
}

async fn template_reset(State(state): State<Shared>, Path(name): Path<String>) -> PageResult {
    let path = state
        .templates
        .custom_path(&name)
        .ok_or(AppError::NotFound)?;
    match tokio::fs::remove_file(&path).await {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(redirect_with(
        &format!("{BASE}/vorlagen"),
        &format!("{name}: wieder die mitgelieferte Vorlage."),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_rows_mark_old_and_new_months() {
        let vpi = crate::vpi::sample::vpi();
        let rows = index_rows(Some(&vpi), Date::parse_month("2025-10"), None);
        let text: Vec<(String, &str, bool, String)> = rows
            .iter()
            .map(|r| (r.month.clone(), r.mark, r.gap, r.change.clone()))
            .collect();
        assert_eq!(
            text,
            [
                ("11/2026".to_owned(), "neu", false, "+1,81 %".to_owned()),
                ("10/2026".to_owned(), "", false, "+1,65 %".to_owned()),
                ("10/2025".to_owned(), "bisher", true, "+0,00 %".to_owned()),
                ("03/2023".to_owned(), "", true, "−3,29 %".to_owned()),
            ]
        );
        assert_eq!(rows[0].value, "123,6");
        assert!(index_rows(None, None, None).is_empty());
    }

    #[test]
    fn accepts_only_own_pages_as_target() {
        assert!(back_path("/objekte/schreiben/neu?vertrag=1&art=index").is_some());
        assert!(back_path("/objekte/schreiben/3/bearbeiten").is_some());
        assert!(back_path("https://example.org/").is_none());
        assert!(back_path("/objekte/schreiben//example.org").is_none());
        assert!(back_path("/eingang/").is_none());
        assert!(back_path("").is_none());
    }
}
