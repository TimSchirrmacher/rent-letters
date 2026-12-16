//! Mietverhältnisse und Sollmieten aus der Eingangskontrolle (Schema rent_check, Rolle
//! rent_check_reader), Einheit und Anschrift aus den Stammdaten (properties_reader). Neue
//! Sollmieten trägt der Service über die Rolle rent_check_amounts_writer ein.

use tokio_postgres::{GenericClient, error::SqlState};

use crate::{
    date::Date,
    legal::{Amount, History},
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
    pub history: History,
    pub today: Date,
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

    /// "Wohnung DG (Dachgeschoss), Musterstraße 1, 12345 Ort"
    pub fn description(&self) -> String {
        let kind = match self.unit_kind.as_str() {
            "commercial" => "Gewerbeeinheit",
            "parking" => "Stellplatz",
            "apartment" | "" => "Wohnung",
            _ => "Mietsache",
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

/// Fehlende Rechte oder Tabellen anderer Services: der Stack ist noch nicht eingerichtet
pub fn is_missing_access(error: &tokio_postgres::Error) -> bool {
    [
        SqlState::INSUFFICIENT_PRIVILEGE,
        SqlState::UNDEFINED_TABLE,
        SqlState::INVALID_SCHEMA_NAME,
        SqlState::UNDEFINED_COLUMN,
    ]
    .iter()
    .any(|code| error.code() == Some(code))
}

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
                    to_char(current_date, 'YYYY-MM-DD')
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
    let amounts = db
        .query(
            "SELECT to_char(valid_from, 'YYYY-MM-DD'), round(base_rent * 100)::bigint,
                    round(prepayment * 100)::bigint, coalesce(reason, '')
             FROM rent_check.amounts WHERE contract_id = $1 ORDER BY valid_from",
            &[&id],
        )
        .await?
        .iter()
        .filter_map(|row| {
            Some(Amount {
                from: Date::parse(row.get(0))?,
                base: row.get(1),
                prepayment: row.get(2),
                reason: row.get(3),
            })
        })
        .collect();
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
        history: History {
            start: date(10).unwrap_or(today),
            end: date(11),
            amounts,
        },
        today,
    }))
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
    pub graduated: bool,
    pub indexed: bool,
}

impl Active {
    pub fn rent(&self) -> String {
        crate::format::euro(self.base_rent)
    }
}

pub async fn active(db: &impl GenericClient) -> Result<Option<Vec<Active>>, AppError> {
    let rows = match db
        .query(
            "SELECT k.id, k.tenant, coalesce(u.name, k.unit, ''), coalesce(p.name, ''),
                    coalesce(round(a.base_rent * 100)::bigint, 0),
                    coalesce(to_char(s.since, 'MM/YYYY'), to_char(k.start_month, 'MM/YYYY')),
                    coalesce('ab ' || to_char(n.valid_from, 'MM/YYYY') || ': ', ''),
                    round(n.base_rent * 100)::bigint,
                    EXISTS (SELECT FROM rent_check.amounts x
                            WHERE x.contract_id = k.id AND x.reason = 'graduated'),
                    EXISTS (SELECT FROM rent_check.amounts x
                            WHERE x.contract_id = k.id AND x.reason = 'index')
             FROM rent_check.contracts k
             LEFT JOIN properties.units u ON u.id = k.unit_id
             LEFT JOIN properties.properties p ON p.id = u.property_id
             CROSS JOIN (SELECT date_trunc('month', current_date)::date AS month) m
             LEFT JOIN LATERAL (
                 SELECT base_rent FROM rent_check.amounts
                 WHERE contract_id = k.id AND valid_from <= greatest(m.month, k.start_month)
                 ORDER BY valid_from DESC LIMIT 1) a ON true
             LEFT JOIN LATERAL (
                 SELECT max(c.valid_from) AS since FROM (
                     SELECT valid_from, base_rent,
                            lag(base_rent) OVER (ORDER BY valid_from) AS previous
                     FROM rent_check.amounts
                     WHERE contract_id = k.id AND valid_from <= greatest(m.month, k.start_month)
                 ) c WHERE c.previous IS NOT NULL AND c.base_rent <> c.previous) s ON true
             LEFT JOIN LATERAL (
                 SELECT valid_from, base_rent FROM rent_check.amounts
                 WHERE contract_id = k.id AND valid_from > greatest(m.month, k.start_month)
                   AND base_rent <> coalesce(a.base_rent, -1)
                 ORDER BY valid_from LIMIT 1) n ON true
             WHERE (k.end_month IS NULL OR k.end_month >= m.month)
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
    Ok(Some(
        rows.iter()
            .map(|row| {
                let next: String = row.get(6);
                let next_rent: Option<i64> = row.get(7);
                Active {
                    id: row.get(0),
                    tenant: row.get(1),
                    unit: row.get(2),
                    property: row.get(3),
                    base_rent: row.get(4),
                    since: row.get(5),
                    next: next_rent.map_or(String::new(), |rent| {
                        format!("{next}{}", crate::format::euro(rent))
                    }),
                    graduated: row.get(8),
                    indexed: row.get(9),
                }
            })
            .collect(),
    ))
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
