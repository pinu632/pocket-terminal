//! Editable request pairs; JSON remains the request execution format.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_ROWS: usize = 256;
pub const BASE: usize = 15;
pub fn source(table: usize) -> usize {
    if table == 0 { 12 } else { 6 }
}
pub fn cell(table: usize, row: usize, column: usize) -> usize {
    BASE + row * 6 + table * 3 + column
}
pub fn position(field: usize) -> Option<(usize, usize, usize)> {
    let offset = field.checked_sub(BASE)?;
    let row = offset / 6;
    (row <= MAX_ROWS).then_some(((offset % 6) / 3, row, offset % 3))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub key: String,
    pub value: String,
    pub description: String,
    pub enabled: bool,
    /// Keep scalar types from Bulk Edit until this value is edited.
    pub original: Value,
}
impl Default for Row {
    fn default() -> Self {
        Self {
            key: String::new(),
            value: String::new(),
            description: String::new(),
            enabled: true,
            original: Value::String(String::new()),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Table {
    pub rows: Vec<Row>,
    pub bulk: bool,
    #[serde(skip)]
    pub source: Option<String>,
    #[serde(skip)]
    pub hydrated: bool,
    #[serde(skip)]
    pub error: Option<String>,
}
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}
impl Table {
    pub fn import(&mut self, text: &str) -> anyhow::Result<()> {
        let values: Map<String, Value> = if text.trim().is_empty() {
            Map::new()
        } else {
            serde_json::from_str(text)?
        };
        let mut rows = Vec::new();
        for (key, values) in values {
            let values = match values {
                Value::Array(values) => values,
                value => vec![value],
            };
            for value in values {
                anyhow::ensure!(
                    !value.is_array() && !value.is_object(),
                    "Values must be scalars or arrays of scalars. Use Bulk Edit to correct them."
                );
                let display = plain(&value);
                let description = self
                    .rows
                    .iter()
                    .find(|row| row.enabled && row.key == key && row.value == display)
                    .map(|row| row.description.clone())
                    .unwrap_or_default();
                rows.push(Row {
                    key: key.clone(),
                    value: display,
                    description,
                    enabled: true,
                    original: value,
                });
            }
        }
        rows.extend(self.rows.iter().filter(|row| !row.enabled).cloned());
        anyhow::ensure!(
            rows.len() <= MAX_ROWS,
            "More than {MAX_ROWS} rows. Use Bulk Edit for larger requests."
        );
        self.rows = rows;
        self.source = Some(text.to_owned());
        self.hydrated = false;
        self.error = None;
        Ok(())
    }
    pub fn json(&self) -> anyhow::Result<String> {
        let mut result = Map::new();
        for row in self
            .rows
            .iter()
            .filter(|row| row.enabled && !row.key.is_empty())
        {
            let value = if plain(&row.original) == row.value {
                row.original.clone()
            } else {
                Value::String(row.value.clone())
            };
            match result.entry(row.key.clone()) {
                serde_json::map::Entry::Vacant(entry) => {
                    entry.insert(value);
                }
                serde_json::map::Entry::Occupied(mut entry) => {
                    let existing = entry.get_mut();
                    if let Value::Array(values) = existing {
                        values.push(value);
                    } else {
                        *existing = Value::Array(vec![existing.clone(), value]);
                    }
                }
            }
        }
        let json = serde_json::to_string_pretty(&result)?;
        anyhow::ensure!(
            json.len() <= crate::ui::editor::LIMIT,
            "Request pairs exceed the editor size limit."
        );
        Ok(json)
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.rows.len() <= MAX_ROWS, "Too many request rows");
        for row in &self.rows {
            anyhow::ensure!(
                [&row.key, &row.value, &row.description]
                    .iter()
                    .all(|text| text.len() <= crate::ui::editor::LIMIT),
                "Request row is too large"
            );
            anyhow::ensure!(
                !row.original.is_object() && !row.original.is_array(),
                "Invalid request row value"
            );
        }
        Ok(())
    }
}

const HEADERS: &[(&str, &[&str])] = &[
    (
        "Accept",
        &[
            "application/json",
            "text/html",
            "text/plain",
            "application/xml",
            "*/*",
        ],
    ),
    (
        "Content-Type",
        &[
            "application/json",
            "application/json; charset=UTF-8",
            "text/plain",
            "application/xml",
            "application/x-www-form-urlencoded",
            "application/octet-stream",
        ],
    ),
    ("Authorization", &["Bearer [token]", "Basic [credentials]"]),
    (
        "Accept-Encoding",
        &["gzip, deflate, br", "gzip", "identity"],
    ),
    (
        "Accept-Language",
        &["en-US,en;q=0.9", "en", "en-GB,en;q=0.9"],
    ),
    (
        "Cache-Control",
        &["no-cache", "no-store", "max-age=0", "max-age=3600"],
    ),
    ("User-Agent", &["Pocket-Terminal/1.0"]),
    ("Origin", &["[base_url]", "http://localhost:3000"]),
    ("Referer", &["[base_url]/"]),
    ("Cookie", &["session=[session_id]"]),
    ("If-None-Match", &["[etag]"]),
    ("If-Modified-Since", &[]),
    ("X-API-Key", &["[api_key]"]),
    ("X-Request-ID", &["[request_id]"]),
    ("X-Correlation-ID", &["[correlation_id]"]),
    ("Range", &["bytes=0-1023", "bytes=0-"]),
    ("Connection", &["keep-alive", "close"]),
];
pub fn suggestions(key: &str, column: usize, query: &str) -> Vec<String> {
    let query = query.to_ascii_lowercase();
    let values: Vec<&str> = if column == 0 {
        HEADERS.iter().map(|(name, _)| *name).collect()
    } else {
        HEADERS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key.trim()))
            .map(|(_, values)| values.to_vec())
            .unwrap_or_default()
    };
    values
        .into_iter()
        .filter(|value| {
            value.to_ascii_lowercase().contains(&query) && !value.eq_ignore_ascii_case(&query)
        })
        .take(7)
        .map(str::to_owned)
        .collect()
}
