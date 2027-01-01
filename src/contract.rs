//! Mietverhältnisse und Sollmieten aus der Eingangskontrolle (Schema rent_check, Rolle
//! rent_check_reader), Einheit und Anschrift aus den Stammdaten (properties_reader). Neue
//! Sollmieten trägt der Service über die Rolle rent_check_amounts_writer ein.

use tokio_postgres::GenericClient;

use crate::{
    components::UnitPart,
    date::Date,
    deposit::{self, Deposit},
    legal::{self, Amount, History, Part, Term},
    modernization::Earlier,
    overdue::{self, Arrears},
    rent::{self, Stored},
    vpi::{self, Vpi},
    web::AppError,
};

pub struct Contract {
    pub id: i32,
    pub tenant: String,
    pub unit: String,
    pub unit_kind: String,
    pub location: String,
    pub property: String,
    pub street: String,
    pub postal_code: String,
    pub city: String,
    /// Wohnfläche in Hundertstel m²
    pub area: Option<i64>,
    /// Komponenten der Einheit, z. B. „Stellplatz 3“, „Einbauküche“
    pub components: Vec<String>,
    /// Komponenten der Einheit zur Auswahl im Formular, dazu inzwischen gelöschte, auf die eine
    /// Sollmiete aufgeteilt ist
    pub unit_parts: Vec<UnitPart>,
    pub history: History,
    pub today: Date,
    /// Amtlicher Verbraucherpreisindex, `None` ohne index-sync
    pub vpi: Option<Vpi>,
    /// Mietvertrag vom (JJJJ-MM-TT) und Klausel zur Mietanpassung aus den Stammdaten in
    /// rent-check, leer ohne Angabe
    pub lease_date: String,
    pub clause: String,
    /// Sprache der Schreiben aus rent-check: "de" oder "en"
    pub language: String,
    /// Mieter aus dem Mietvertrag (lease-contracts) für die Anrede: Herr, Frau, Firma oder
    /// leer, Vorname, Nachname. Leer ohne passenden Vertrag oder ohne Leserecht.
    pub addressees: Vec<Addressee>,
    /// Andere vermietete Wohnungen aus dem eigenen Bestand als Vergleichswohnungen, die
    /// ähnlichste Fläche zuerst
    pub comparables: Vec<Comparable>,
    /// Gespeicherte Schreiben über Erhöhungen nach Modernisierung, für Sperren und Grenzen
    pub modernizations: Vec<Earlier>,
    /// Seit wann Mietrecht II gilt, None: noch nicht in Kraft
    pub reform: Option<Date>,
    /// Das Objekt liegt in einem Gebiet mit gesenkter Kappungsgrenze (Verordnung nach § 558
    /// Abs. 3 BGB), None: in den Stammdaten nicht angegeben
    pub reduced_cap: Option<bool>,
    /// Rückstand laut Eingangskontrolle, für die Zahlungserinnerung
    pub arrears: Arrears,
    /// Kaution laut Eingangskontrolle, für ihre Abrechnung
    pub deposit: Deposit,
    /// Schreiben, das gerade bearbeitet wird. Es zählt nicht als frühere Erhöhung.
    pub letter_id: Option<i32>,
}

impl Contract {
    /// Die VPI-Reihe mit dem Basisjahr aus dem Formular: die amtliche, sonst auf das Basisjahr
    /// umgerechnet, wenn das geht. Ohne gültiges Jahr oder ohne Umrechnung die amtliche.
    pub fn series(&self, basis: &str) -> Option<std::borrow::Cow<'_, Vpi>> {
        let vpi = self.vpi.as_ref()?;
        match basis.trim().parse::<i16>() {
            Ok(year) if year != vpi.base_year => Some(
                vpi.rebased(year)
                    .map_or(std::borrow::Cow::Borrowed(vpi), std::borrow::Cow::Owned),
            ),
            _ => Some(std::borrow::Cow::Borrowed(vpi)),
        }
    }
}

/// Vergleichswohnung aus dem eigenen Bestand (§ 558a Abs. 2 Nr. 4 BGB)
pub struct Comparable {
    pub unit_id: i32,
    /// Zeile für das Schreiben, ohne Namen der Mieter
    pub line: String,
    /// Nettokaltmiete der Wohnung ohne Komponenten je m², in Cent
    pub per_square_metre: i64,
}

/// Vermietete Wohnungen außer `unit` mit Fläche und heutiger Sollmiete, nach Abstand der
/// Fläche zu `area` sortiert
async fn comparables(
    db: &impl GenericClient,
    unit: Option<i32>,
    area: Option<i64>,
    language: &str,
) -> Result<Vec<Comparable>, AppError> {
    let english = language == "en";
    let number = |hundredths: i64| {
        let text = crate::format::decimal(hundredths);
        if english {
            text.replace(',', ".")
        } else {
            text
        }
    };
    let rows = match db
        .query(
            "SELECT u.id, coalesce(p.street, ''), coalesce(p.postal_code, ''),
                    coalesce(p.city, ''), u.name, coalesce(u.location, ''),
                    round(u.area * 100)::bigint, round(u.rooms * 100)::bigint, p.year_built,
                    round((a.base_rent - coalesce((SELECT sum(ap.rent)
                                                   FROM rent_check.amount_parts ap
                                                   WHERE ap.contract_id = a.contract_id
                                                     AND ap.valid_from = a.valid_from), 0))
                          * 100)::bigint
             FROM properties.units u
             JOIN properties.properties p ON p.id = u.property_id
             JOIN rent_check.contracts k ON k.unit_id = u.id
                  AND k.start_month <= date_trunc('month', current_date)
                  AND (k.end_month IS NULL OR k.end_month >= date_trunc('month', current_date))
             JOIN LATERAL (SELECT * FROM rent_check.amounts a
                           WHERE a.contract_id = k.id
                             AND a.valid_from <= date_trunc('month', current_date)
                           ORDER BY a.valid_from DESC LIMIT 1) a ON true
             WHERE u.kind = 'apartment' AND u.area > 0 AND u.id IS DISTINCT FROM $1
             ORDER BY p.name, u.name",
            &[&unit],
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) if is_missing_access(&error) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut list: Vec<(i64, Comparable)> = rows
        .iter()
        .map(|row| {
            let unit_area: i64 = row.get(6);
            let rent: i64 = row.get(9);
            let per_square_metre = crate::legal::per_square_metre(rent, unit_area);
            let place = format!("{} {}", row.get::<_, &str>(2), row.get::<_, &str>(3));
            let mut parts: Vec<String> = [row.get::<_, &str>(1), place.trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            let location: &str = row.get(5);
            let apartment = if english { "Apartment" } else { "Wohnung" };
            parts.push(if location.is_empty() {
                format!("{apartment} {}", row.get::<_, &str>(4))
            } else {
                format!("{apartment} {} ({location})", row.get::<_, &str>(4))
            });
            if let Some(year) = row.get::<_, Option<i16>>(8) {
                parts.push(if english {
                    format!("built {year}")
                } else {
                    format!("Baujahr {year}")
                });
            }
            parts.push(format!("{} m²", number(unit_area)));
            if let Some(rooms) = row.get::<_, Option<i64>>(7) {
                parts.push(if english {
                    format!("{} rooms", number(rooms))
                } else {
                    format!("{} Zimmer", number(rooms))
                });
            }
            // Normale Leerzeichen, damit eine abgetippte Zeile gleich ist
            let rent = crate::format::amount(per_square_metre);
            let line = if english {
                let rent: String = rent
                    .chars()
                    .map(|c| match c {
                        '.' => ',',
                        ',' => '.',
                        c => c,
                    })
                    .collect();
                format!("{}: net rent €{rent} per m²", parts.join(", "))
            } else {
                format!("{}: Nettokaltmiete {rent} € je m²", parts.join(", "))
            };
            let distance = area.map_or(0, |area| (area - unit_area).abs());
            (
                distance,
                Comparable {
                    unit_id: row.get(0),
                    line,
                    per_square_metre,
                },
            )
        })
        .collect();
    list.sort_by_key(|(distance, _)| *distance);
    Ok(list.into_iter().map(|(_, comparable)| comparable).collect())
}

impl Contract {
    /// "Musterstraße 1, 12345 Ort"
    pub fn address(&self) -> String {
        let place = format!("{} {}", self.postal_code, self.city);
        [self.street.trim(), place.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// "Wohnung DG (Dachgeschoss), Musterstraße 1, 12345 Ort", englisch "Apartment DG …"
    pub fn description_in(&self, language: &str) -> String {
        let english = language == "en";
        let kind = match (self.unit_kind.as_str(), english) {
            ("commercial", false) => "Gewerbeeinheit",
            ("commercial", true) => "Commercial unit",
            ("parking", false) => "Stellplatz",
            ("parking", true) => "Parking space",
            ("apartment" | "", false) => "Wohnung",
            ("apartment" | "", true) => "Apartment",
            (_, false) => "Mietsache",
            (_, true) => "Rental property",
        };
        let mut text = if self.unit.is_empty() {
            kind.to_owned()
        } else if self.unit.to_lowercase().contains(&kind.to_lowercase()) {
            self.unit.clone()
        } else {
            format!("{kind} {}", self.unit)
        };
        if !self.location.is_empty() && self.location != self.unit {
            text.push_str(&format!(" ({})", self.location));
        }
        if !self.components.is_empty() {
            text.push_str(if english { " with " } else { " mit " });
            text.push_str(&join_in(&self.components, language));
        }
        let address = self.address();
        if !address.is_empty() {
            text.push_str(", ");
            text.push_str(&address);
        }
        text
    }

    /// Anschrift des Mieters für das Fenster des Briefs
    pub fn recipient(&self) -> String {
        let place = format!("{} {}", self.postal_code, self.city);
        [self.tenant.as_str(), self.street.trim(), place.trim()]
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Anrede (Herr, Frau, Firma oder leer), Vorname und Nachname eines Mieters
pub type Addressee = (String, String, String);

/// Mieter des neuesten Mietvertrags der Einheit aus lease-contracts, wenn alle seine Nachnamen
/// im Namen des Mietverhältnisses vorkommen. Leer, solange die Leserolle fehlt.
async fn addressees(
    db: &impl GenericClient,
    unit: i32,
    tenant: &str,
) -> Result<Vec<Addressee>, AppError> {
    Ok(lease_tenants(db, unit, tenant)
        .await?
        .into_iter()
        .map(|(salutation, first, last, _)| (salutation, first, last))
        .collect())
}

/// Anrede, Vorname, Nachname und E-Mail-Adresse eines Mieters
type LeaseTenant = (String, String, String, String);

/// Wie [`addressees`], mit E-Mail-Adresse
async fn lease_tenants(
    db: &impl GenericClient,
    unit: i32,
    tenant: &str,
) -> Result<Vec<LeaseTenant>, AppError> {
    let readable: bool = db
        .query_one(
            "SELECT count(*) = 3 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = 'lease_contracts'
               AND c.relname IN ('leases', 'lease_tenants', 'tenants')
               AND has_schema_privilege(n.oid, 'USAGE')
               AND has_table_privilege(c.oid, 'SELECT')",
            &[],
        )
        .await?
        .get(0);
    if !readable {
        return Ok(Vec::new());
    }
    let rows = db
        .query(
            "SELECT l.id, t.salutation, t.first_name, t.last_name, coalesce(t.email, '')
             FROM lease_contracts.leases l
             JOIN lease_contracts.lease_tenants lt ON lt.lease_id = l.id
             JOIN lease_contracts.tenants t ON t.id = lt.tenant_id
             WHERE l.unit_id = $1
             ORDER BY l.created_at DESC, l.id DESC, lt.position",
            &[&unit],
        )
        .await?;
    let tenant = tenant.to_lowercase();
    let mut leases: Vec<(i32, Vec<LeaseTenant>)> = Vec::new();
    for row in &rows {
        let id: i32 = row.get(0);
        let person = (row.get(1), row.get(2), row.get(3), row.get(4));
        match leases.iter_mut().find(|(lease, _)| *lease == id) {
            Some((_, people)) => people.push(person),
            None => leases.push((id, vec![person])),
        }
    }
    Ok(leases
        .into_iter()
        .map(|(_, people)| people)
        .find(|people| {
            people
                .iter()
                .all(|(_, _, last, _)| tenant.contains(&last.to_lowercase()))
        })
        .unwrap_or_default())
}

/// E-Mail-Adressen der Mieter eines Mietverhältnisses aus lease-contracts, mit Namen. Leer,
/// wenn das Mietverhältnis, die Einheit oder die Leserolle fehlt.
pub async fn emails(
    db: &impl GenericClient,
    contract: i32,
) -> Result<Vec<(String, String)>, AppError> {
    let row = match db
        .query_opt(
            "SELECT unit_id, tenant FROM rent_check.contracts WHERE id = $1",
            &[&contract],
        )
        .await
    {
        Ok(row) => row,
        Err(error) if is_missing_access(&error) => None,
        Err(error) => return Err(error.into()),
    };
    let Some((Some(unit), tenant)) =
        row.map(|row| (row.get::<_, Option<i32>>(0), row.get::<_, String>(1)))
    else {
        return Ok(Vec::new());
    };
    let mut list: Vec<(String, String)> = Vec::new();
    for (_, first, last, email) in lease_tenants(db, unit, &tenant).await? {
        let email = email.trim().to_owned();
        if !crate::mail::is_address(&email) {
            continue;
        }
        let name = format!("{first} {last}").trim().to_owned();
        match list
            .iter_mut()
            .find(|(a, _)| a.eq_ignore_ascii_case(&email))
        {
            Some((_, names)) => *names = format!("{names} und {name}"),
            None => list.push((email, name)),
        }
    }
    Ok(list)
}

impl Contract {
    /// Persönliche Anrede: aus dem Mietvertrag mit Herr/Frau, sonst mit dem Namen des
    /// Mietverhältnisses, z. B. „Sehr geehrte Frau Muster, sehr geehrter Herr Muster,“ oder
    /// „Guten Tag Anna und Ben Muster,“
    pub fn greeting(&self, language: &str) -> String {
        let english = language == "en";
        let mut parts: Vec<String> = Vec::new();
        for (salutation, first, last) in &self.addressees {
            let part = match (salutation.as_str(), english) {
                ("Frau", false) => format!("Sehr geehrte Frau {last}"),
                ("Herr", false) => format!("Sehr geehrter Herr {last}"),
                ("Firma", false) => "Sehr geehrte Damen und Herren".to_owned(),
                (_, false) => format!("Guten Tag {}", format!("{first} {last}").trim()),
                ("Frau", true) => format!("Dear Ms {last}"),
                ("Herr", true) => format!("Dear Mr {last}"),
                ("Firma", true) => "Dear Sir or Madam".to_owned(),
                (_, true) => format!("Dear {}", format!("{first} {last}").trim()),
            };
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        if parts.is_empty() {
            let name = self.tenant.trim();
            return match (name.is_empty(), english) {
                (true, false) => "Sehr geehrte Damen und Herren,".into(),
                (true, true) => "Dear Sir or Madam,".into(),
                (false, false) => format!("Guten Tag {name},"),
                (false, true) => format!("Dear {name},"),
            };
        }
        // Nach der ersten Anrede klein weiter: „…, sehr geehrter Herr …,“
        let rest: Vec<String> = parts
            .iter()
            .skip(1)
            .map(|part| {
                if english {
                    part.clone()
                } else {
                    let mut chars = part.chars();
                    chars
                        .next()
                        .map(|c| c.to_lowercase().chain(chars).collect())
                        .unwrap_or_default()
                }
            })
            .collect();
        let mut text = parts[0].clone();
        for part in rest {
            text.push_str(", ");
            text.push_str(&part);
        }
        text.push(',');
        text
    }
}

/// „A“, „A und B“, „A, B und C“, englisch „A, B and C“
pub fn join_in(items: &[String], language: &str) -> String {
    let and = if language == "en" { "and" } else { "und" };
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {and} {last}", rest.join(", ")),
    }
}

pub use common::access::is_missing_access;

pub const NO_ACCESS: &str = "Die Mietverhältnisse der Eingangskontrolle sind nicht lesbar. \
    Der Stack richtet die Leserechte ein (db-init), danach erscheinen sie hier.";

pub async fn load(db: &impl GenericClient, id: i32) -> Result<Option<Contract>, AppError> {
    let row = db
        .query_opt(
            "SELECT k.id, k.tenant, coalesce(u.name, k.unit, ''), coalesce(u.kind, ''),
                    coalesce(u.location, ''), coalesce(p.name, ''), coalesce(p.street, ''),
                    coalesce(p.postal_code, ''), coalesce(p.city, ''),
                    round(u.area * 100)::bigint,
                    to_char(k.start_month, 'YYYY-MM-DD'), to_char(k.end_month, 'YYYY-MM-DD'),
                    to_char(current_date, 'YYYY-MM-DD'), u.id,
                    coalesce(to_jsonb(k) ->> 'lease_date', ''),
                    coalesce(to_jsonb(k) ->> 'adjustment_clause', ''),
                    coalesce(to_jsonb(k) ->> 'language', 'de'),
                    (to_jsonb(p) ->> 'reduced_cap')::boolean, to_jsonb(k) ->> 'projection_cap'
             FROM rent_check.contracts k
             LEFT JOIN properties.units u ON u.id = k.unit_id
             LEFT JOIN properties.properties p ON p.id = u.property_id
             WHERE k.id = $1",
            &[&id],
        )
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let amounts = amounts(db, Some(id)).await?;
    let mut amounts: Vec<Amount> = amounts.into_iter().map(|(_, amount)| amount).collect();
    let terms = terms(db, Some(id)).await?;
    let unit_id: Option<i32> = row.get(13);
    let mut unit_parts = match unit_id {
        Some(unit) => components(db, unit).await?,
        None => Vec::new(),
    };
    let components = unit_parts.iter().map(|part| part.name.clone()).collect();
    for part in amounts.iter().flat_map(|amount| &amount.parts) {
        if let Some(id) = part.id
            && !unit_parts.iter().any(|other| other.id == id)
        {
            unit_parts.push(UnitPart {
                id,
                name: part.name.clone(),
                ..UnitPart::default()
            });
        }
    }
    rent::attach(&mut amounts, &compositions(db, id).await?);
    let date = |index: usize| row.get::<_, Option<&str>>(index).and_then(Date::parse);
    let today = date(12).ok_or_else(|| anyhow::anyhow!("Datum der Datenbank unlesbar"))?;
    Ok(Some(Contract {
        id: row.get(0),
        tenant: row.get(1),
        unit: row.get(2),
        unit_kind: row.get(3),
        location: row.get(4),
        property: row.get(5),
        street: row.get(6),
        postal_code: row.get(7),
        city: row.get(8),
        area: row.get(9),
        components,
        unit_parts,
        history: History {
            start: date(10).unwrap_or(today),
            end: date(11),
            amounts,
            terms: terms.into_iter().map(|(_, term)| term).collect(),
            cap: cap(row.get(17), row.get(18)),
        },
        today,
        vpi: vpi::load(db).await?,
        // Über to_jsonb, damit es auch vor der Migration 0011 von rent-check geht
        lease_date: row.get(14),
        clause: row.get(15),
        language: row.get(16),
        comparables: comparables(db, unit_id, row.get(9), row.get(16)).await?,
        modernizations: modernizations(db, id).await?,
        reform: reform(db).await?,
        // Ebenso vor der Migration 0008 von properties
        reduced_cap: row.get(17),
        arrears: overdue::load(db, id).await?,
        deposit: deposit::load(db, id).await?,
        letter_id: None,
        addressees: match unit_id {
            Some(unit) => addressees(db, unit, row.get(1)).await?,
            None => Vec::new(),
        },
    }))
}

/// Heute nach der Uhr der Datenbank
pub async fn today(db: &impl GenericClient) -> Result<Date, AppError> {
    let row = db
        .query_one("SELECT to_char(current_date, 'YYYY-MM-DD')", &[])
        .await?;
    Date::parse(row.get(0)).ok_or_else(|| anyhow::anyhow!("Datum der Datenbank unlesbar").into())
}

/// Schreiben eines Mietverhältnisses über Erhöhungen nach Modernisierung
async fn modernizations(db: &impl GenericClient, contract: i32) -> Result<Vec<Earlier>, AppError> {
    Ok(db
        .query(
            "SELECT id, to_char(letter_date, 'YYYY-MM-DD'), to_char(effective_month, 'YYYY-MM-DD'),
                    recorded OR mailed_at IS NOT NULL OR posted_on IS NOT NULL,
                    round((new_base - old_base) * 100)::bigint, inputs
             FROM rent_letters.letters
             WHERE contract_id = $1 AND kind = 'modernization' AND dropped_at IS NULL
             ORDER BY id",
            &[&contract],
        )
        .await?
        .iter()
        .filter_map(|row| {
            let dates = (Date::parse(row.get(1))?, Date::parse(row.get(2))?);
            let input = crate::form::Input::from_json(row.get(5));
            Some(Earlier::new(
                row.get(0),
                dates,
                row.get(3),
                row.get(4),
                &input,
            ))
        })
        .collect())
}

/// Sollmieten eines oder aller Mietverhältnisse, nach Monat aufsteigend
async fn amounts(
    db: &impl GenericClient,
    contract: Option<i32>,
) -> Result<Vec<(i32, Amount)>, AppError> {
    let mut amounts: Vec<(i32, Amount)> = db
        .query(
            // Den Indexmonat gibt es erst ab rent-check 0.11, über JSON auch ohne die Spalte
            "SELECT contract_id, to_char(valid_from, 'YYYY-MM-DD'),
                    round(base_rent * 100)::bigint, round(prepayment * 100)::bigint,
                    coalesce(reason, ''), to_jsonb(a) ->> 'index_month'
             FROM rent_check.amounts a WHERE $1::int IS NULL OR contract_id = $1
             ORDER BY contract_id, valid_from",
            &[&contract],
        )
        .await?
        .iter()
        .filter_map(|row| {
            Some((
                row.get(0),
                Amount {
                    from: Date::parse(row.get(1))?,
                    base: row.get(2),
                    prepayment: row.get(3),
                    reason: row.get(4),
                    parts: Vec::new(),
                    charges: Vec::new(),
                    index_month: row.get::<_, Option<&str>>(5).and_then(Date::parse),
                },
            ))
        })
        .collect();
    for (contract, from, part) in parts(db, contract).await? {
        if let Some((_, amount)) = amounts
            .iter_mut()
            .find(|(id, amount)| *id == contract && amount.from == from)
        {
            amount.parts.push(part);
        }
    }
    Ok(amounts)
}

/// Kappungsgrenze in Prozent: 15, wenn es beim Objekt steht oder beim Mietverhältnis für die
/// fiktiven Erhöhungen eingestellt ist (rent_check.contracts.projection_cap), sonst 20
fn cap(reduced: Option<bool>, projection: Option<&str>) -> i64 {
    if reduced == Some(true) || projection == Some("15") {
        legal::REDUCED_CAP
    } else {
        legal::CAP
    }
}

/// Vertragsarten (rent_check.terms). Leer, solange rent-check sie noch nicht kennt.
async fn terms(
    db: &impl GenericClient,
    contract: Option<i32>,
) -> Result<Vec<(i32, Term)>, AppError> {
    let rows = match db
        .query(
            "SELECT contract_id, kind, to_char(valid_from, 'YYYY-MM-DD'),
                    to_char(valid_until, 'YYYY-MM-DD')
             FROM rent_check.terms WHERE $1::int IS NULL OR contract_id = $1
             ORDER BY contract_id, valid_from",
            &[&contract],
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) if is_missing_access(&error) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some((
                row.get(0),
                Term {
                    kind: row.get(1),
                    from: Date::parse(row.get(2))?,
                    until: row.get::<_, Option<&str>>(3).and_then(Date::parse),
                },
            ))
        })
        .collect())
}

/// Aufteilung der Kaltmiete auf Komponenten: (Mietverhältnis, Monat, Teil)
async fn parts(
    db: &impl GenericClient,
    contract: Option<i32>,
) -> Result<Vec<(i32, Date, Part)>, AppError> {
    let rows = match db
        .query(
            "SELECT a.contract_id, to_char(a.valid_from, 'YYYY-MM-DD'), a.part_id,
                    coalesce(c.name, 'Komponente ' || a.part_id), round(a.rent * 100)::bigint
             FROM rent_check.amount_parts a
             LEFT JOIN properties.unit_parts c ON c.id = a.part_id
             WHERE $1::int IS NULL OR a.contract_id = $1
             ORDER BY a.valid_from, c.name",
            &[&contract],
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) if is_missing_access(&error) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some((
                row.get(0),
                Date::parse(row.get(1))?,
                Part {
                    id: Some(row.get(2)),
                    name: row.get(3),
                    rent: row.get(4),
                },
            ))
        })
        .collect())
}

/// Frei benannte Teile der Sollmieten aus früheren Schreiben (rent_letters.compositions)
async fn compositions(db: &impl GenericClient, contract: i32) -> Result<Vec<Stored>, AppError> {
    Ok(db
        .query(
            "SELECT to_char(valid_from, 'YYYY-MM-DD'), round(base_rent * 100)::bigint,
                    round(prepayment * 100)::bigint, items
             FROM rent_letters.compositions WHERE contract_id = $1",
            &[&contract],
        )
        .await?
        .iter()
        .filter_map(|row| {
            Some(Stored {
                from: Date::parse(row.get(0))?,
                base: row.get(1),
                prepayment: row.get(2),
                items: row.get(3),
            })
        })
        .collect())
}

/// Komponenten einer Einheit (properties.unit_parts)
async fn components(db: &impl GenericClient, unit: i32) -> Result<Vec<UnitPart>, AppError> {
    match db
        .query(
            "SELECT id, kind, name FROM properties.unit_parts WHERE unit_id = $1
             ORDER BY array_position(ARRAY['parking', 'garage', 'kitchen', 'furniture',
                                           'garden', 'other'], kind), name",
            &[&unit],
        )
        .await
    {
        Ok(rows) => Ok(rows
            .iter()
            .map(|row| UnitPart {
                id: row.get(0),
                kind: row.get(1),
                name: row.get(2),
            })
            .collect()),
        Err(error) if is_missing_access(&error) => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

/// Laufendes oder künftiges Mietverhältnis für die Auswahl auf der Übersicht
pub struct Active {
    pub id: i32,
    pub tenant: String,
    pub unit: String,
    pub property: String,
    pub base_rent: i64,
    /// Kaltmiete unverändert seit, MM/JJJJ
    pub since: String,
    /// Nächste hinterlegte Änderung, z. B. "ab 10/2027: 810,00 €"
    pub next: String,
    /// Vertragsart heute: standard, graduated oder index
    pub kind: String,
    /// z. B. „Staffelmiete bis 06/2027“, leer bei standard
    pub term: String,
    /// Nächste rechtliche Möglichkeit, wenn keine Änderung vereinbart ist
    pub possible: String,
    /// Art der Einheit aus properties (apartment, commercial, …), leer ohne Einheit
    pub unit_kind: String,
    /// Sollmieten und Vertragsarten, für die anstehenden Aufgaben (due.rs)
    pub history: History,
}

impl Active {
    /// Schreiben zu diesem Mietverhältnis: Adresse, Bezeichnung, ob sie zur Vertragsart passen
    pub fn letter_kinds(&self) -> Vec<(&'static str, &'static str, bool)> {
        crate::form::Kind::choices(&self.kind)
    }

    pub fn rent(&self) -> String {
        crate::format::euro(self.base_rent)
    }
}

/// Vertragsart im Monat, z. B. „Staffelmiete bis 06/2027“, leer bei einem normalen Mietvertrag.
/// Ist schon eine andere vereinbart, folgt sie: „normaler Mietvertrag, ab 03/2027 Staffelmiete
/// bis 02/2030“.
pub fn term_label(history: &History, month: Date) -> String {
    let mut label = current_term(history, month);
    let upcoming = history.terms.iter().find(|term| term.from > month);
    if let Some(term) = upcoming.filter(|term| term.kind != "standard" || !label.is_empty()) {
        let kind = match term.kind.as_str() {
            "graduated" => "Staffelmiete",
            "index" => "Indexmiete",
            _ => "normaler Mietvertrag",
        };
        if label.is_empty() {
            label = "normaler Mietvertrag".into();
        }
        label.push_str(&format!(", ab {} {kind}", term.from.short_month()));
        if let Some(end) = history.term_end(term) {
            label.push_str(&format!(" bis {}", end.short_month()));
        }
    }
    label
}

fn current_term(history: &History, month: Date) -> String {
    let kind = history.kind_at(month);
    let label = match kind {
        "graduated" => "Staffelmiete",
        "index" => "Indexmiete",
        _ => return String::new(),
    };
    match history.term_at(month) {
        Some(term) => match term.until {
            Some(until) => format!("{label} bis {}", until.short_month()),
            None if kind == "graduated" => {
                let last = history
                    .amounts
                    .iter()
                    .rev()
                    .find(|amount| amount.reason == "graduated")
                    .map(|amount| amount.from.short_month());
                match last {
                    Some(last) => format!("{label} bis zur Stufe {last}"),
                    None => label.to_owned(),
                }
            }
            None => format!("{label} seit {}", term.from.short_month()),
        },
        None => format!("{label} (laut Sollmieten)"),
    }
}

pub async fn active(db: &impl GenericClient) -> Result<Option<Vec<Active>>, AppError> {
    let rows = match db
        .query(
            "SELECT k.id, k.tenant, coalesce(u.name, k.unit, ''), coalesce(p.name, ''),
                    to_char(k.start_month, 'YYYY-MM-DD'), to_char(k.end_month, 'YYYY-MM-DD'),
                    to_char(current_date, 'YYYY-MM-DD'), coalesce(u.kind, ''),
                    (to_jsonb(p) ->> 'reduced_cap')::boolean, to_jsonb(k) ->> 'projection_cap'
             FROM rent_check.contracts k
             LEFT JOIN properties.units u ON u.id = k.unit_id
             LEFT JOIN properties.properties p ON p.id = u.property_id
             WHERE (k.end_month IS NULL OR k.end_month >= date_trunc('month', current_date))
               AND coalesce(u.kind, '') <> 'solar'
             ORDER BY p.name NULLS LAST, u.name NULLS LAST, k.start_month",
            &[],
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) if is_missing_access(&error) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut amounts = amounts(db, None).await?;
    let mut terms = terms(db, None).await?;
    let mut list = Vec::new();
    for row in &rows {
        let id: i32 = row.get(0);
        let date = |index: usize| row.get::<_, Option<&str>>(index).and_then(Date::parse);
        let today = date(6).ok_or_else(|| anyhow::anyhow!("Datum der Datenbank unlesbar"))?;
        let start = date(4).unwrap_or(today);
        let take_amounts: Vec<Amount> = amounts
            .extract_if(.., |(contract, _)| *contract == id)
            .map(|(_, amount)| amount)
            .collect();
        let take_terms: Vec<Term> = terms
            .extract_if(.., |(contract, _)| *contract == id)
            .map(|(_, term)| term)
            .collect();
        let history = History {
            start,
            end: date(5),
            amounts: take_amounts,
            terms: take_terms,
            cap: cap(row.get(8), row.get(9)),
        };
        // Bei künftigen Mietverhältnissen zählt der erste Monat
        let month = today.first_of_month().max(start);
        let base_rent = history.at(month).map_or(0, |amount| amount.base);
        let since = history.unchanged_since(month.add_months(1));
        let next = history
            .next_change(month)
            .map(|amount| {
                format!(
                    "ab {}: {}",
                    amount.from.short_month(),
                    crate::format::euro(amount.base)
                )
            })
            .unwrap_or_default();
        let possible = history
            .next_possible(today)
            .map(|possibility| possibility.describe(today))
            .unwrap_or_default();
        list.push(Active {
            id,
            tenant: row.get(1),
            unit: row.get(2),
            property: row.get(3),
            base_rent,
            since: since.short_month(),
            next,
            kind: history.kind_at(month).to_owned(),
            term: term_label(&history, month),
            possible,
            unit_kind: row.get(7),
            history,
        });
    }
    Ok(Some(list))
}

/// Absender der Schreiben
#[derive(Clone, Default)]
pub struct Sender {
    pub name: String,
    pub street: String,
    pub postal_code: String,
    pub city: String,
    pub phone: String,
    pub email: String,
    pub iban: String,
    pub bank: String,
    pub signature: String,
    pub plural: bool,
}

impl Sender {
    pub fn is_complete(&self) -> bool {
        [&self.name, &self.street, &self.postal_code, &self.city]
            .iter()
            .all(|value| !value.trim().is_empty())
    }

    pub fn context(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "strasse": self.street,
            "plz": self.postal_code,
            "ort": self.city,
            "telefon": self.phone,
            "email": self.email,
            "iban": self.iban,
            "bank": self.bank,
            "unterschrift": if self.signature.trim().is_empty() { &self.name } else { &self.signature },
            "mehrere": self.plural,
        })
    }
}

/// Seit wann Mietrecht II gilt
pub async fn reform(db: &impl GenericClient) -> Result<Option<Date>, AppError> {
    let row = db
        .query_opt(
            "SELECT to_char(tenancy_reform, 'YYYY-MM-DD') FROM rent_letters.settings",
            &[],
        )
        .await?;
    Ok(row
        .and_then(|row| row.get::<_, Option<String>>(0))
        .and_then(|date| Date::parse(&date)))
}

pub async fn sender(db: &impl GenericClient) -> Result<Sender, AppError> {
    let row = db
        .query_opt(
            "SELECT name, street, postal_code, city, phone, email, iban, bank, signature, plural
             FROM rent_letters.sender",
            &[],
        )
        .await?;
    Ok(row.map_or_else(Sender::default, |row| Sender {
        name: row.get(0),
        street: row.get(1),
        postal_code: row.get(2),
        city: row.get(3),
        phone: row.get(4),
        email: row.get(5),
        iban: row.get(6),
        bank: row.get(7),
        signature: row.get(8),
        plural: row.get(9),
    }))
}
