/*!
    Every task Dendri worked on: what was asked, each thing it did, what it said
    and how it ended. The history page lists and searches them, and Dendri looks
    things up in them when the user asks about something from before.
*/

use rusqlite::{params, Connection, Row};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{all_of, any_of, Archive, ArchiveError};

/// What started a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Asked,
    Workflow,
    Schedule,
}

/// How a task ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Finished,
    Stopped,
    Failed,
}

/// One thing Dendri did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// The tool's name, such as `click`.
    pub tool: String,
    /// What it did; nothing when the text looked like a secret.
    pub what: Option<String>,
    /// Why it did not work, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// One task. Texts are missing where they looked like a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// When it started, in seconds since 1970.
    pub at: i64,
    /// How long it took, in seconds.
    pub took: u64,
    pub source: Source,
    pub asked: Option<String>,
    /// The model that worked on it.
    pub model: String,
    pub actions: Vec<Action>,
    pub reply: Option<String>,
    pub ended: Ended,
}

/// A task that is kept, with the number it is kept under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub id: i64,
    pub task: Task,
}

/// Which tasks to look for: all of these that are given have to fit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wanted {
    /// Words that have to be in the task, all of them, the last maybe unfinished.
    pub words: String,
    /// The earliest and latest start, in seconds since 1970.
    pub since: Option<i64>,
    pub until: Option<i64>,
}

/// The tasks in an archive. Clones share it.
#[derive(Clone)]
pub struct Tasks(Archive);

const COLUMNS: &str =
    "tasks.id, tasks.at, tasks.took, tasks.source, tasks.asked, tasks.model, tasks.actions, tasks.reply, tasks.ended";
/// The plus keeps the search in order of `id`: going through `at` first would sort every task there is.
const IN_TIME: &str = "+tasks.at >= ?1 AND +tasks.at <= ?2";

impl Tasks {
    pub fn new(archive: Archive) -> Self {
        Self(archive)
    }

    /// Changes when a task is added or deleted, or anything else in the archive changes.
    pub fn revision(&self) -> u64 {
        self.0.revision()
    }

    pub fn add(&self, task: &Task) -> Result<(), ArchiveError> {
        self.0.change(|connection| insert(connection, task))
    }

    /// The newest `most` tasks that fit, newest first.
    pub fn newest(&self, wanted: &Wanted, most: usize) -> Result<Vec<Kept>, ArchiveError> {
        let (since, until, most) = limits(wanted, most);
        self.0.read(|connection| match all_of(&wanted.words) {
            Some(words) => listed(
                connection,
                &format!(
                    "SELECT {COLUMNS} FROM tasks_words JOIN tasks ON tasks.id = tasks_words.rowid
                     WHERE tasks_words MATCH ?3 AND {IN_TIME}
                     ORDER BY tasks_words.rowid DESC LIMIT ?4"
                ),
                params![since, until, words, most],
            ),
            None => listed(
                connection,
                &format!(
                    "SELECT {COLUMNS} FROM tasks WHERE {IN_TIME}
                     ORDER BY tasks.id DESC LIMIT ?3"
                ),
                params![since, until, most],
            ),
        })
    }

    /** The `most` tasks that fit any of the words best, or the newest ones when
    there are no words to go by. */
    pub fn closest(&self, wanted: &Wanted, most: usize) -> Result<Vec<Kept>, ArchiveError> {
        let Some(words) = any_of([wanted.words.as_str()]) else {
            return self.newest(wanted, most);
        };
        let (since, until, most) = limits(wanted, most);
        self.0.read(|connection| {
            listed(
                connection,
                &format!(
                    "SELECT {COLUMNS} FROM tasks_words JOIN tasks ON tasks.id = tasks_words.rowid
                     WHERE tasks_words MATCH ?3 AND {IN_TIME}
                     ORDER BY tasks_words.rank, tasks.id DESC LIMIT ?4"
                ),
                params![since, until, words, most],
            )
        })
    }

    /// How many tasks hold every word of `words`, or how many there are when it is empty.
    pub fn count(&self, words: &str) -> Result<usize, ArchiveError> {
        self.0.read(|connection| {
            let count: i64 = match all_of(words) {
                Some(words) => connection
                    .prepare_cached("SELECT count(*) FROM tasks_words WHERE tasks_words MATCH ?1")?
                    .query_row([words], |row| row.get(0))?,
                None => connection
                    .prepare_cached("SELECT count(*) FROM tasks")?
                    .query_row([], |row| row.get(0))?,
            };
            Ok(usize::try_from(count).unwrap_or_default())
        })
    }

    pub fn delete(&self, id: i64) -> Result<(), ArchiveError> {
        self.0.delete(|connection| {
            connection.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// How many tasks started before `at`.
    pub fn count_before(&self, at: i64) -> Result<usize, ArchiveError> {
        let count: i64 = self.0.read(|connection| {
            Ok(connection
                .prepare_cached("SELECT count(*) FROM tasks WHERE at < ?1")?
                .query_row([at], |row| row.get(0))?)
        })?;
        Ok(usize::try_from(count).unwrap_or_default())
    }

    /// Deletes every task that started before `at`, and returns how many there were.
    pub fn delete_before(&self, at: i64) -> Result<usize, ArchiveError> {
        if self.count_before(at)? == 0 {
            return Ok(0);
        }
        self.0
            .delete(|connection| Ok(connection.execute("DELETE FROM tasks WHERE at < ?1", [at])?))
    }

    /// Deletes every task.
    pub fn clear(&self) -> Result<(), ArchiveError> {
        self.0.delete(|connection| {
            connection.execute("DELETE FROM tasks", [])?;
            Ok(())
        })
    }
}

/// The time limits and the most rows, as the queries take them.
fn limits(wanted: &Wanted, most: usize) -> (i64, i64, i64) {
    (
        wanted.since.unwrap_or(i64::MIN),
        wanted.until.unwrap_or(i64::MAX),
        i64::try_from(most).unwrap_or(i64::MAX),
    )
}

fn insert(connection: &Connection, task: &Task) -> Result<(), ArchiveError> {
    connection
        .prepare_cached(
            "INSERT INTO tasks (at, took, source, asked, model, actions, reply, ended)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            task.at,
            i64::try_from(task.took).unwrap_or(i64::MAX),
            serde_json::to_string(&task.source)?,
            task.asked,
            task.model,
            serde_json::to_string(&task.actions)?,
            task.reply,
            serde_json::to_string(&task.ended)?,
        ])?;
    Ok(())
}

fn listed(
    connection: &Connection,
    query: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<Kept>, ArchiveError> {
    let mut statement = connection.prepare_cached(query)?;
    let rows = statement.query_map(values, kept)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn kept(row: &Row<'_>) -> Result<Kept, rusqlite::Error> {
    Ok(Kept {
        id: row.get(0)?,
        task: Task {
            at: row.get(1)?,
            took: row.get::<_, i64>(2)?.try_into().unwrap_or_default(),
            source: from_json(row, 3)?,
            asked: row.get(4)?,
            model: row.get(5)?,
            actions: from_json(row, 6)?,
            reply: row.get(7)?,
            ended: from_json(row, 8)?,
        },
    })
}

fn from_json<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> Result<T, rusqlite::Error> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Folder;
    use super::super::EarlierFiles;
    use super::*;

    fn task(at: i64, asked: &str, did: &str, reply: &str) -> Task {
        Task {
            at,
            took: 3,
            source: Source::Asked,
            asked: Some(asked.to_owned()),
            model: "Sonnet".into(),
            actions: vec![Action {
                tool: "click".into(),
                what: Some(did.to_owned()),
                problem: None,
            }],
            reply: Some(reply.to_owned()),
            ended: Ended::Finished,
        }
    }

    fn tasks() -> Tasks {
        let tasks = Tasks::new(Archive::in_memory().expect("an archive"));
        for task in [
            task(
                10,
                "find my tax form",
                "Open 2025-tax.pdf",
                "It is in Documents.",
            ),
            task(20, "play some jazz", "Open Spotify", "Playing."),
            task(30, "email the tax office", "Open Outlook", "Sent."),
        ] {
            tasks.add(&task).expect("kept");
        }
        tasks
    }

    fn asked(found: Result<Vec<Kept>, ArchiveError>) -> Vec<String> {
        found
            .expect("a list")
            .into_iter()
            .filter_map(|kept| kept.task.asked)
            .collect()
    }

    fn words(words: &str) -> Wanted {
        Wanted {
            words: words.into(),
            ..Wanted::default()
        }
    }

    #[test]
    fn tasks_come_back_as_they_were_newest_first() {
        let tasks = Tasks::new(Archive::in_memory().expect("an archive"));
        let odd = Task {
            source: Source::Schedule,
            asked: None,
            actions: vec![
                Action {
                    tool: "type_text".into(),
                    what: None,
                    problem: Some("Declined".into()),
                },
                Action {
                    tool: "click".into(),
                    what: Some("Click \"Save\"".into()),
                    problem: None,
                },
            ],
            reply: None,
            ended: Ended::Failed,
            ..task(5, "", "", "")
        };
        tasks.add(&odd).expect("kept");
        tasks.add(&task(9, "next", "", "ok")).expect("kept");
        let all = tasks.newest(&Wanted::default(), 10).expect("a list");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].task.asked.as_deref(), Some("next"));
        assert_eq!(all[1].task, odd);
        assert_eq!(tasks.newest(&Wanted::default(), 1).expect("one").len(), 1);
        assert_eq!(tasks.count("save"), Ok(1));
    }

    #[test]
    fn every_word_counts_wherever_it_is_in_the_task() {
        let tasks = tasks();
        assert_eq!(asked(tasks.newest(&words("tax"), 9)).len(), 2);
        assert_eq!(
            asked(tasks.newest(&words("tax documents"), 9)),
            ["find my tax form"]
        );
        assert_eq!(asked(tasks.newest(&words("spot"), 9)), ["play some jazz"]);
        assert_eq!(
            asked(tasks.newest(&words("forms"), 9)),
            ["find my tax form"]
        );
        assert!(asked(tasks.newest(&words("tax jazz"), 9)).is_empty());
        assert_eq!(tasks.count("tax"), Ok(2));
        assert_eq!(tasks.count("\"* OR"), Ok(0));
    }

    #[test]
    fn the_closest_tasks_need_only_some_of_the_words() {
        let tasks = tasks();
        let found = asked(tasks.closest(&words("where did I put that tax form"), 2));
        assert_eq!(found, ["find my tax form", "email the tax office"]);
        let in_time = Wanted {
            since: Some(15),
            until: Some(25),
            ..Wanted::default()
        };
        assert_eq!(asked(tasks.closest(&in_time, 9)), ["play some jazz"]);
        let late = Wanted {
            since: Some(15),
            ..words("tax")
        };
        assert_eq!(asked(tasks.closest(&late, 9)), ["email the tax office"]);
    }

    #[test]
    fn a_deleted_task_is_gone_from_the_file_too() {
        let folder = Folder::new("tasks-deleted");
        let archive = Archive::open(&folder.file("dendri.db"), &EarlierFiles::none())
            .expect("the archive opens");
        let tasks = Tasks::new(archive);
        for (at, name) in [(1, "Zanzibar"), (2, "Yokohama"), (3, "Xanadu")] {
            let trip = format!("book a trip to {name}");
            tasks.add(&task(at, &trip, &trip, &trip)).expect("kept");
        }
        assert!(folder.holds("Zanzibar") && folder.holds("zanzibar"));
        let first = tasks.newest(&words("zanzibar"), 1).expect("a list")[0].id;
        tasks.delete(first).expect("deleted");
        assert_eq!(tasks.count("zanzibar"), Ok(0));
        assert!(!folder.holds("Zanzibar") && !folder.holds("zanzibar"));
        assert!(folder.holds("Yokohama"));

        assert_eq!(tasks.delete_before(3), Ok(1));
        assert_eq!(tasks.delete_before(3), Ok(0));
        assert!(!folder.holds("Yokohama") && !folder.holds("yokohama"));
        assert_eq!(tasks.count(""), Ok(1));

        tasks.clear().expect("cleared");
        assert_eq!(tasks.count(""), Ok(0));
        assert!(!folder.holds("Xanadu") && !folder.holds("xanadu"));
    }
}
