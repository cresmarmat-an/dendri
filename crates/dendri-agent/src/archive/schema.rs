/*!
    The tables, and how a file made by an earlier version gets the newer ones.
    A change to the tables is one more step at the end of `STEPS`; the steps
    already there never change, because files out there were made with them.
*/

use rusqlite::{Connection, TransactionBehavior};

/// Each step brings a file from one version to the next, the first from an empty file.
const STEPS: &[&str] = &[include_str!("tables.sql")];

/// Runs the steps a file has not had yet, each whole or not at all.
pub fn bring_up_to_date(connection: &mut Connection) -> Result<(), rusqlite::Error> {
    for (index, step) in STEPS.iter().enumerate() {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if usize::try_from(done).is_ok_and(|done| done > index) {
            continue;
        }
        transaction.execute_batch(step)?;
        transaction.pragma_update(None, "user_version", index as i64 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_run_once() {
        let mut connection = Connection::open_in_memory().expect("a database");
        for _ in 0..2 {
            bring_up_to_date(&mut connection).expect("the tables are made");
        }
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("a version");
        assert_eq!(version, STEPS.len() as i64);
    }

    /// A file from a newer Dendri opens in this one, which leaves its tables as they are.
    #[test]
    fn a_newer_file_is_left_as_it_is() {
        let mut connection = Connection::open_in_memory().expect("a database");
        bring_up_to_date(&mut connection).expect("the tables are made");
        connection
            .pragma_update(None, "user_version", 99)
            .expect("set");
        bring_up_to_date(&mut connection).expect("nothing to do");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("a version");
        assert_eq!(version, 99);
    }
}
