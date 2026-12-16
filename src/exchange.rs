//! Export der Liste der Schreiben als CSV oder JSON.
//!
//! CSV für Excel und LibreOffice: Semikolon, UTF-8 mit BOM, Dezimalkomma, Datum als
//! JJJJ-MM-TT. JSON für Skripte: eine Liste von Objekten, Beträge als Zahl in Euro.

use anyhow::anyhow;
use axum::{
    http::header,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::web::AppError;

pub enum Cell {
    Text(Option<String>),
    Int(Option<i64>),
    /// Cent
    Money(Option<i64>),
}

impl Cell {
    fn csv(&self) -> String {
        match self {
            Self::Text(Some(text)) => protect(text),
            Self::Int(Some(number)) => number.to_string(),
            Self::Money(Some(cents)) => decimal(*cents, ','),
            Self::Text(None) | Self::Int(None) | Self::Money(None) => String::new(),
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::Text(Some(text)) => Value::from(text.as_str()),
            Self::Int(Some(number)) => Value::from(*number),
            Self::Money(Some(cents)) => decimal(*cents, '.')
                .parse()
                .map_or(Value::Null, Value::Number),
            Self::Text(None) | Self::Int(None) | Self::Money(None) => Value::Null,
        }
    }
}

/// Excel führt Zellen, die mit = + - @ beginnen, als Formel aus. Ein Apostroph davor macht
/// sie zu Text. Wichtig, weil Verwendungszwecke von Fremden stammen. Der Import entfernt es.
fn protect(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// -123456 → "-1234,56"
fn decimal(cents: i64, separator: char) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let value = cents.unsigned_abs();
    format!("{sign}{}{separator}{:02}", value / 100, value % 100)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct FormatQuery {
    pub format: String,
}

pub struct Table {
    /// Dateiname ohne Endung
    name: String,
    columns: &'static [&'static str],
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    pub fn new(name: impl Into<String>, columns: &'static [&'static str]) -> Self {
        Self {
            name: name.into(),
            columns,
            rows: Vec::new(),
        }
    }

    /// Als Datei zum Herunterladen, `format` "json" oder sonst CSV
    pub fn download(&self, format: &str) -> Result<Response, AppError> {
        let (content_type, extension, body) = if format == "json" {
            ("application/json", "json", self.json()?)
        } else {
            ("text/csv; charset=utf-8", "csv", self.csv()?)
        };
        let disposition = format!("attachment; filename=\"{}.{extension}\"", self.name);
        Ok((
            [
                (header::CONTENT_TYPE, content_type.to_owned()),
                (header::CONTENT_DISPOSITION, disposition),
            ],
            body,
        )
            .into_response())
    }

    fn csv(&self) -> anyhow::Result<Vec<u8>> {
        let mut writer = csv::WriterBuilder::new()
            .delimiter(b';')
            .terminator(csv::Terminator::CRLF)
            .from_writer(b"\xEF\xBB\xBF".to_vec());
        writer.write_record(self.columns)?;
        for row in &self.rows {
            writer.write_record(row.iter().map(Cell::csv))?;
        }
        writer.into_inner().map_err(|error| anyhow!("CSV: {error}"))
    }

    fn json(&self) -> anyhow::Result<Vec<u8>> {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                let object: Map<String, Value> = self
                    .columns
                    .iter()
                    .zip(row)
                    .map(|(column, cell)| ((*column).to_owned(), cell.json()))
                    .collect();
                Value::Object(object)
            })
            .collect();
        let mut body = serde_json::to_vec_pretty(&rows)?;
        body.push(b'\n');
        Ok(body)
    }
}
