//! Repeats the work of a sample in SQL. A copy has the same rows and events as
//! the original, with later times, new identifiers and new numbers. Thus it is
//! what the same commands would make at a later time.

use std::{collections::HashMap, path::Path};

use rusqlite::{Connection, params_from_iter, types::Value};
use serde_json::Value as Json;
use uuid::{Builder, Uuid};

use super::{SampleError, past::Span};

/// The tables with rows of a task. Each other table has only rows that all
/// copies share.
const TABLES: [&str; 7] = [
    "tasks",
    "relations",
    "task_labels",
    "task_metadata",
    "comments",
    "artifacts",
    "events",
];

/// The columns, and also the values in an event, that are times.
const TIMES: [&str; 6] = [
    "created_at",
    "updated_at",
    "due_at",
    "taken_at",
    "edited_at",
    "occurred_at",
];

/// Copies all tasks, and each event after `after`. Each copy is one `step` later
/// than the copy before it. No program may have the store open.
pub(crate) fn add(store: &Path, after: i64, copies: u32, step: Span) -> Result<(), SampleError> {
    let mut connection = Connection::open(store)?;

    // One transaction in the WAL file would write everything two times.
    connection.pragma_update_and_check(None, "journal_mode", "OFF", |_| Ok(()))?;
    connection.pragma_update(None, "synchronous", "OFF")?;
    connection.pragma_update(None, "foreign_keys", false)?;

    let transaction = connection.transaction()?;
    let original = Original::read(&transaction, after)?;

    for number in 1..=i64::from(copies) {
        original.copy(&transaction, number, step)?;
    }

    transaction.execute(
        "UPDATE lanes SET next_task_number = 1 + (next_task_number - 1) * (1 + ?1)",
        [copies],
    )?;
    transaction.commit()?;
    connection.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;

    Ok(())
}

struct Original {
    tables: Vec<Table>,
    /// The number of events, and also the distance between two copies.
    events: i64,
    /// The number of tasks for each lane, by its identifier and by its key.
    tasks: HashMap<String, i64>,
    /// The identifiers that each copy replaces.
    ids: Vec<(String, Uuid)>,
}

struct Table {
    name: &'static str,
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
}

impl Table {
    fn read(store: &Connection, name: &'static str, after: i64) -> Result<Self, SampleError> {
        let condition = if name == "events" {
            format!("WHERE number > {after} ORDER BY number")
        } else {
            String::new()
        };
        let mut query = store.prepare(&format!("SELECT * FROM {name} {condition}"))?;
        let columns: Vec<_> = query.column_names().map(String::from).collect();
        let rows = query
            .query_map([], |row| (0..columns.len()).map(|at| row.get(at)).collect())?
            .collect::<Result<_, _>>()?;

        Ok(Self {
            name,
            columns,
            rows,
        })
    }

    fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column == name)
    }
}

impl Original {
    fn read(store: &Connection, after: i64) -> Result<Self, SampleError> {
        let tables = TABLES
            .into_iter()
            .map(|name| Table::read(store, name, after))
            .collect::<Result<Vec<_>, _>>()?;
        let mut tasks = HashMap::new();
        let mut lanes = store.prepare("SELECT id, key, next_task_number - 1 FROM lanes")?;
        let mut lanes = lanes.query([])?;

        while let Some(lane) = lanes.next()? {
            for name in [0, 1] {
                tasks.insert(lane.get(name)?, lane.get(2)?);
            }
        }

        let ids = tables.iter().filter_map(|table| {
            let id = table.column("id")?;

            Some(table.rows.iter().filter_map(move |row| match &row[id] {
                Value::Text(text) => Some((text.clone(), Uuid::try_parse(text).ok()?)),
                _ => None,
            }))
        });

        Ok(Self {
            events: store.query_row(
                "SELECT count(*) FROM events WHERE number > ?1",
                [after],
                |row| row.get(0),
            )?,
            tasks,
            ids: ids.flatten().collect(),
            tables,
        })
    }

    fn copy(&self, store: &Connection, number: i64, step: Span) -> Result<(), SampleError> {
        let later = number * step.millis();
        let copy = Copy {
            original: self,
            number,
            later,
            ids: self
                .ids
                .iter()
                .map(|(text, id)| (text.as_str(), moved(*id, later).to_string()))
                .collect(),
        };

        for table in &self.tables {
            let places = vec!["?"; table.columns.len()].join(", ");
            let columns = table.columns.join(", ");
            let mut insert = store.prepare_cached(&format!(
                "INSERT INTO {} ({columns}) VALUES ({places})",
                table.name
            ))?;

            for row in &table.rows {
                let values = copy.row(table, row)?;

                insert.execute(params_from_iter(values))?;
            }
        }

        Ok(())
    }
}

/// The time is the first part of an identifier, so the order of the identifiers
/// stays the order of creation.
fn moved(id: Uuid, later: i64) -> Uuid {
    let bytes = id.as_bytes();
    let mut time = [0; 8];
    let mut rest = [0; 10];

    time[2..].copy_from_slice(&bytes[..6]);
    rest.copy_from_slice(&bytes[6..]);

    Builder::from_unix_timestamp_millis(
        u64::from_be_bytes(time).saturating_add_signed(later),
        &rest,
    )
    .into_uuid()
}

struct Copy<'a> {
    original: &'a Original,
    number: i64,
    later: i64,
    ids: HashMap<&'a str, String>,
}

impl Copy<'_> {
    fn row(&self, table: &Table, row: &[Value]) -> Result<Vec<Value>, SampleError> {
        let lane = table.column("lane_id").map(|lane| &row[lane]);

        table
            .columns
            .iter()
            .zip(row)
            .map(|(column, value)| {
                Ok(match (column.as_str(), value) {
                    ("number", Value::Integer(number)) => {
                        Value::Integer(number + self.number * self.numbers(lane))
                    }
                    ("version", Value::Integer(version)) => {
                        Value::Integer(version + self.number * self.original.events)
                    }
                    (column, Value::Integer(time)) if TIMES.contains(&column) => {
                        Value::Integer(time + self.later)
                    }
                    ("changes", Value::Text(changes)) => {
                        let mut changes = serde_json::from_str(changes)?;

                        self.change(&mut changes, "");

                        Value::Text(changes.to_string())
                    }
                    (_, Value::Text(text)) => {
                        Value::Text(self.ids.get(text.as_str()).unwrap_or(text).clone())
                    }
                    (_, value) => value.clone(),
                })
            })
            .collect()
    }

    /// The numbers that one copy uses: of the tasks in a lane, or of the events.
    fn numbers(&self, lane: Option<&Value>) -> i64 {
        match lane {
            Some(Value::Text(lane)) => self.original.tasks[lane],
            _ => self.original.events,
        }
    }

    /// `name` is the nearest name above the value that is not `old` or `new`.
    fn change(&self, value: &mut Json, name: &str) {
        match value {
            Json::Object(values) => {
                for (key, value) in values {
                    let name = if key == "old" || key == "new" {
                        name
                    } else {
                        key
                    };

                    self.change(value, name);
                }
            }
            Json::Array(values) => {
                for value in values {
                    self.change(value, name);
                }
            }
            Json::Number(number) if TIMES.contains(&name) => {
                if let Some(time) = number.as_i64() {
                    *value = (time + self.later).into();
                }
            }
            Json::String(text) if name == "key" => {
                if let Some((lane, number)) = text.split_once('-')
                    && let Ok(number) = number.parse::<i64>()
                {
                    let number = number + self.number * self.original.tasks[lane];

                    *text = format!("{lane}-{number}");
                }
            }
            Json::String(text) => {
                if let Some(id) = self.ids.get(text.as_str()) {
                    text.clone_from(id);
                }
            }
            Json::Null | Json::Bool(_) | Json::Number(_) => {}
        }
    }
}
