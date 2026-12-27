/* Named values, such as whether learning is on. */
CREATE TABLE settings (
    name TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

/* What Dendri learned about the user. `same` is the text in lower case, to find a note that is there already. */
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    text TEXT NOT NULL,
    same TEXT NOT NULL,
    learned INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    uses INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX notes_same ON notes (same);
CREATE INDEX notes_most_used ON notes (uses DESC, learned DESC);

/* The running conversation, one row or none. */
CREATE TABLE conversation (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    state TEXT NOT NULL
);

/* Every task: what was asked, what Dendri did for it as JSON, and how it ended. */
CREATE TABLE tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    took INTEGER NOT NULL,
    source TEXT NOT NULL,
    asked TEXT,
    model TEXT NOT NULL,
    actions TEXT NOT NULL,
    reply TEXT,
    ended TEXT NOT NULL
);
CREATE INDEX tasks_at ON tasks (at);

/* The words in both, for searching. They read their text from the tables, and triggers keep them in step. */
CREATE VIRTUAL TABLE notes_words USING fts5 (
    text,
    content = 'notes',
    content_rowid = 'id',
    tokenize = 'porter unicode61 remove_diacritics 2'
);
CREATE VIEW tasks_text AS
SELECT
    id,
    asked,
    (SELECT group_concat(value ->> 'what', ' ') FROM json_each(actions)) AS did,
    reply
FROM tasks;
CREATE VIRTUAL TABLE tasks_words USING fts5 (
    asked,
    did,
    reply,
    content = 'tasks_text',
    content_rowid = 'id',
    tokenize = 'porter unicode61 remove_diacritics 2'
);

/* A deleted word leaves the index at once, not when it is next tidied. */
INSERT INTO notes_words (notes_words, rank) VALUES ('secure-delete', 1);
INSERT INTO tasks_words (tasks_words, rank) VALUES ('secure-delete', 1);

CREATE TRIGGER notes_added AFTER INSERT ON notes BEGIN
    INSERT INTO notes_words (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER notes_removed AFTER DELETE ON notes BEGIN
    INSERT INTO notes_words (notes_words, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER notes_changed AFTER UPDATE OF text ON notes BEGIN
    INSERT INTO notes_words (notes_words, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO notes_words (rowid, text) VALUES (new.id, new.text);
END;

CREATE TRIGGER tasks_added AFTER INSERT ON tasks BEGIN
    INSERT INTO tasks_words (rowid, asked, did, reply)
    VALUES (
        new.id,
        new.asked,
        (SELECT group_concat(value ->> 'what', ' ') FROM json_each(new.actions)),
        new.reply
    );
END;
CREATE TRIGGER tasks_removed AFTER DELETE ON tasks BEGIN
    INSERT INTO tasks_words (tasks_words, rowid, asked, did, reply)
    VALUES (
        'delete',
        old.id,
        old.asked,
        (SELECT group_concat(value ->> 'what', ' ') FROM json_each(old.actions)),
        old.reply
    );
END;
