use rusqlite::{Connection, TransactionBehavior, params};
use trasker_domain::HistoryId;

use crate::store::StoreError;

/// The format of the tables. `PRAGMA user_version` holds it.
const FORMAT_VERSION: i64 = 1;

/// Marks the file as a store of trasker: "trsk" in ASCII.
const APPLICATION_ID: i64 = 0x7472_736b;

const TABLES: &str = include_str!("schema.sql");

pub(super) fn create(connection: &mut Connection, history: HistoryId) -> Result<(), StoreError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

    transaction.execute_batch(TABLES)?;
    transaction.execute(
        "INSERT INTO store (id, history_id) VALUES (1, ?1)",
        params![history.to_string()],
    )?;
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", FORMAT_VERSION)?;
    transaction.commit()?;

    Ok(())
}

/// Refuses a file that this program cannot use, and changes nothing.
pub(super) fn check(connection: &Connection) -> Result<(), StoreError> {
    let pragma = |name| connection.pragma_query_value(None, name, |row| row.get::<_, i64>(0));

    if pragma("application_id")? != APPLICATION_ID {
        return Err(StoreError::NotAStore);
    }

    match pragma("user_version")? {
        FORMAT_VERSION => Ok(()),
        found if found > FORMAT_VERSION => Err(StoreError::NewerFormat {
            found,
            supported: FORMAT_VERSION,
        }),
        found => Err(StoreError::Damaged(format!("format {found} is not known"))),
    }
}
