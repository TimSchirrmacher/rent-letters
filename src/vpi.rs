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
    /// Umgerechnet aus der amtlichen Reihe mit diesem Basisjahr, None für die amtliche Reihe
    pub rebased_from: Option<i16>,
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

    /// Durchschnitt der zwölf Monatswerte eines Jahres in Hundertsteln, None ohne alle zwölf.
    /// Im Basisjahr selbst ist er 100: so ist das Basisjahr festgelegt („2020 = 100“).
    pub fn yearly_average(&self, year: i32) -> Option<i64> {
        let months: Vec<i64> = self
            .values
            .iter()
            .filter(|(month, _)| month.year == year)
            .map(|(_, value)| *value)
            .collect();
        (months.len() == 12).then(|| crate::legal::div_round(months.iter().sum(), 12))
    }

    /// Die Reihe auf ein anderes Basisjahr umgerechnet: jeder Wert mal 100 durch den
    /// Jahresdurchschnitt des neuen Basisjahrs, wie Destatis auf eine Nachkommastelle gerundet.
    /// None, wenn für das Jahr nicht alle zwölf Monatswerte vorliegen.
    pub fn rebased(&self, year: i16) -> Option<Vpi> {
        if year == self.base_year {
            return Some(self.clone());
        }
        let average = self.yearly_average(i32::from(year))?;
        if average <= 0 {
            return None;
        }
        let values = self
            .values
            .iter()
            .map(|(month, value)| {
                // Zehntel: Wert × 100 / Durchschnitt, in Hundertsteln mal 10
                let tenths = crate::legal::div_round(value * 1000, average);
                (*month, tenths * 10)
            })
            .collect();
        Some(Vpi {
            base_year: year,
            values,
            rebased_from: Some(self.rebased_from.unwrap_or(self.base_year)),
        })
    }

    /// Kurzbeschreibung für das Formular, z. B. „VPI 2020 = 100, zuletzt 11/2026: 124,3“
    pub fn describe(&self) -> String {
        let origin = match self.rebased_from {
            Some(official) => format!(" (umgerechnet aus der amtlichen Reihe {official} = 100)"),
            None => String::new(),
        };
        match self.latest() {
            Some((month, value)) => format!(
                "VPI {} = 100{origin}, zuletzt {}: {}",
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
    Ok(Some(Vpi {
        base_year,
        values,
        rebased_from: None,
    }))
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
            rebased_from: None,
        }
    }

    #[test]
    fn rebases_to_year_with_twelve_months() {
        let d = |text: &str| Date::parse_month(text).unwrap();
        // 2015 im Mittel 95,0 in der Reihe 2020 = 100
        let mut values: Vec<(Date, i64)> = (1..=12)
            .map(|month| {
                (
                    d(&format!("2015-{month:02}")),
                    if month <= 6 { 9_400 } else { 9_600 },
                )
            })
            .collect();
        values.extend((1..=12).map(|month| (d(&format!("2020-{month:02}")), 10_000)));
        values.push((d("2026-11"), 12_360));
        let vpi = Vpi {
            base_year: 2020,
            values,
            rebased_from: None,
        };
        // Im eigenen Basisjahr ist der Durchschnitt 100
        assert_eq!(vpi.yearly_average(2020), Some(10_000));
        let old = vpi.rebased(2015).unwrap();
        assert_eq!(old.base_year, 2015);
        assert_eq!(old.yearly_average(2015), Some(10_000));
        // 123,6 × 100 / 95 = 130,105… → 130,1
        assert_eq!(old.get(d("2026-11")), Some(13_010));
        assert!(
            old.describe()
                .contains("umgerechnet aus der amtlichen Reihe 2020")
        );
        // Zurück auf 2020 und ohne vollständiges Jahr
        assert_eq!(old.rebased(2020).unwrap().get(d("2020-05")), Some(10_000));
        assert!(vpi.rebased(2026).is_none());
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
