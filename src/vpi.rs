//! Amtlicher Verbraucherpreisindex für Deutschland, abgerufen von index-sync (Schema indices).
//! Werte in Hundertsteln wie die übrigen Indexwerte.

use tokio_postgres::GenericClient;

use crate::{date::Date, web::AppError};

/// Monatswerte der aktuellen Reihe, also der mit dem neuesten Basisjahr
#[derive(Clone, Debug)]
pub struct Vpi {
    /// z. B. 2020 für „2020 = 100“
    pub base_year: i16,
    /// Monatserster und Wert, nach Monat aufsteigend
    pub values: Vec<(Date, i64)>,
}

impl Vpi {
    pub fn get(&self, month: Date) -> Option<i64> {
        let month = month.first_of_month();
        self.values
            .binary_search_by(|(other, _)| other.cmp(&month))
            .ok()
            .map(|index| self.values[index].1)
    }

    /// Zuletzt veröffentlichter Monat
    pub fn latest(&self) -> Option<(Date, i64)> {
        self.values.last().copied()
    }

    /// Kurzbeschreibung für das Formular, z. B. „VPI 2020 = 100, zuletzt 11/2026: 124,3“
    pub fn describe(&self) -> String {
        match self.latest() {
            Some((month, value)) => format!(
                "VPI {} = 100, zuletzt {}: {}",
                self.base_year,
                month.short_month(),
                crate::format::decimal(value)
            ),
            None => String::new(),
        }
    }
}

/// Die Werte aus `indices.vpi_current`. `None`, solange index-sync nichts abgerufen hat oder die
/// Leserolle `index_reader` fehlt, etwa bevor der Stack mit dem neuen db-init aktualisiert ist.
pub async fn load(db: &impl GenericClient) -> Result<Option<Vpi>, AppError> {
    // Über pg_class statt über den Namen: so scheitert die Prüfung nicht an fehlenden Rechten
    let readable: bool = db
        .query_one(
            "SELECT coalesce((SELECT has_schema_privilege(n.oid, 'USAGE')
                                     AND has_table_privilege(c.oid, 'SELECT')
                              FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                              WHERE n.nspname = 'indices' AND c.relname = 'vpi_current'), false)",
            &[],
        )
        .await?
        .get(0);
    if !readable {
        return Ok(None);
    }
    let rows = db
        .query(
            "SELECT to_char(month, 'YYYY-MM-DD'), round(value * 100)::bigint, base_year
             FROM indices.vpi_current ORDER BY month",
            &[],
        )
        .await?;
    let Some(base_year) = rows.first().map(|row| row.get::<_, i16>(2)) else {
        return Ok(None);
    };
    let values = rows
        .iter()
        .filter_map(|row| Some((Date::parse(row.get(0))?, row.get(1))))
        .collect();
    Ok(Some(Vpi { base_year, values }))
}

#[cfg(test)]
pub mod sample {
    use super::*;

    /// VPI 2020 = 100 mit einigen Monaten, passend zu den Beispielen der Tests
    pub fn vpi() -> Vpi {
        let d = |text| Date::parse_month(text).unwrap();
        Vpi {
            base_year: 2020,
            values: vec![
                (d("2023-03"), 11_740),
                (d("2025-10"), 12_140),
                (d("2026-10"), 12_340),
                (d("2026-11"), 12_360),
            ],
        }
    }

    #[test]
    fn finds_months() {
        let vpi = vpi();
        assert_eq!(vpi.get(Date::parse("2025-10-17").unwrap()), Some(12_140));
        assert_eq!(vpi.get(Date::parse_month("2025-11").unwrap()), None);
        assert_eq!(vpi.latest().map(|(_, value)| value), Some(12_360));
        assert_eq!(vpi.describe(), "VPI 2020 = 100, zuletzt 11/2026: 123,6");
    }
}
