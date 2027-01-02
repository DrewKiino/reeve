use std::path::{Path, PathBuf};

use rusqlite::functions::FunctionFlags;
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{Map, Number, Value};

use crate::common::raw_lines::LineDecompressor;

pub struct Answer {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

pub fn ask(database_path: &Path, question: &str) -> Result<Answer, String> {
    let connection = open_for_reading(database_path)?;
    add_functions(&connection, database_path).map_err(describe_failure)?;
    let mut statement = connection.prepare(question).map_err(describe_failure)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut rows = statement.query([]).map_err(describe_failure)?;
    let mut answered = Vec::new();
    while let Some(row) = rows.next().map_err(describe_failure)? {
        answered.push(
            (0..columns.len())
                .map(|column| row.get_ref(column).map(json_value))
                .collect::<rusqlite::Result<Vec<Value>>>()
                .map_err(describe_failure)?,
        );
    }
    Ok(Answer {
        columns,
        rows: answered,
    })
}

impl Answer {
    pub fn as_json(&self) -> String {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                Value::Object(
                    self.columns
                        .iter()
                        .cloned()
                        .zip(row.iter().cloned())
                        .collect::<Map<String, Value>>(),
                )
            })
            .collect();
        format!("{}\n", Value::Array(rows))
    }

    pub fn as_lines(&self) -> String {
        let mut lines = format!("{}\n", self.columns.join("\t"));
        for row in &self.rows {
            let cells: Vec<String> = row.iter().map(on_one_line).collect();
            lines.push_str(&cells.join("\t"));
            lines.push('\n');
        }
        lines
    }
}

fn on_one_line(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text
            .replace('\\', "\\\\")
            .replace('\t', "\\t")
            .replace('\n', "\\n"),
        other => other.to_string(),
    }
}

fn open_for_reading(database_path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("{} cannot be read: {error}", database_path.display()))
}

fn add_functions(connection: &Connection, database_path: &Path) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8;
    let lines = RawLines::of(database_path)?;
    connection.create_scalar_function("record_json", 1, flags, move |arguments| {
        arguments
            .get::<Option<i64>>(0)?
            .map(|record_id| lines.record_json(record_id))
            .transpose()
            .map(Option::flatten)
    })?;
    let lines = RawLines::of(database_path)?;
    connection.create_scalar_function("tool_result", 1, flags, move |arguments| {
        arguments
            .get::<Option<String>>(0)?
            .map(|tool_call_id| lines.tool_result(&tool_call_id))
            .transpose()
            .map(Option::flatten)
    })
}

struct RawLines {
    connection: Connection,
    line_decompressor: LineDecompressor,
}

impl RawLines {
    fn of(database_path: &Path) -> rusqlite::Result<RawLines> {
        Ok(RawLines {
            connection: Connection::open_with_flags(
                PathBuf::from(database_path),
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?,
            line_decompressor: LineDecompressor::default(),
        })
    }

    fn record_json(&self, record_id: i64) -> rusqlite::Result<Option<String>> {
        self.line_decompressor
            .line_of_a_record(&self.connection, record_id)
            .map(|line| line.map(|line| String::from_utf8_lossy(&line).into_owned()))
            .map_err(|failure| rusqlite::Error::UserFunctionError(failure.into()))
    }

    fn tool_result(&self, tool_call_id: &str) -> rusqlite::Result<Option<String>> {
        let record_id: Option<i64> = self
            .connection
            .prepare_cached("SELECT result_record_id FROM tool_call WHERE tool_call_id = ?1")?
            .query_row(params![tool_call_id], |row| row.get(0))
            .optional()?
            .flatten();
        let Some(record) = record_id
            .map(|record_id| self.record_json(record_id))
            .transpose()?
            .flatten()
            .and_then(|line| serde_json::from_str::<Value>(&line).ok())
        else {
            return Ok(None);
        };
        let result = record["message"]["content"]
            .as_array()
            .and_then(|blocks| {
                blocks
                    .iter()
                    .find(|block| block["tool_use_id"].as_str() == Some(tool_call_id))
            })
            .map(|block| &block["content"]);
        Ok(result.map(|result| match result {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.to_string(),
        }))
    }
}

fn json_value(value: ValueRef) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(integer) => Value::Number(integer.into()),
        ValueRef::Real(real) => Number::from_f64(real).map_or(Value::Null, Value::Number),
        ValueRef::Text(text) => Value::String(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => Value::String(format!("[{} bytes]", bytes.len())),
    }
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the database could not answer: {error}")
}
