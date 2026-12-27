// Renames files the user handed to Dendri, all in one go so one yes covers them.
use std::path::Path;

use dendri_core::tr;
use serde_json::{json, Value};

use crate::files::{self, Rename};
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "rename_files";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Give files or folders the user handed over new names, in the folders they are in. Put every file in one call. It never replaces a file: a name that is taken is refused. Read the files first when their names should say what is in them, and keep each one's extension.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "files": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "The file's full path now." },
                                "name": { "type": "string", "description": "Its new name with its extension, and no folder." }
                            },
                            "required": ["path", "name"]
                        }
                    }
                },
                "required": ["files"]
            })
        },
        summarize: |args| {
            let changes: Vec<String> = changes(args)
                .unwrap_or_default()
                .iter()
                .map(|change| {
                    let now = Path::new(&change.path)
                        .file_name()
                        .map_or_else(|| change.path.clone(), |name| name.to_string_lossy().into_owned());
                    format!("{now} \u{2192} {}", change.name)
                })
                .collect();
            tr!("Rename {}", changes.join(", "))
        },
        mark: None,
        run,
    }
}

fn changes(args: &Value) -> Result<Vec<Rename>, AgentError> {
    let bad = || AgentError::BadArguments {
        tool: NAME.to_owned(),
        detail: "`files` must be a list of `path` and `name`".to_owned(),
    };
    let files = args
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(bad)?;
    if files.is_empty() {
        return Err(bad());
    }
    files
        .iter()
        .map(|file| {
            let text = |key: &str| file.get(key).and_then(Value::as_str).map(str::to_owned);
            Ok(Rename {
                path: text("path").ok_or_else(bad)?,
                name: text("name").ok_or_else(bad)?,
            })
        })
        .collect()
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let said = files::rename(&context.handed, &changes(args)?)?;
    Ok(ToolOutput {
        // The result says it all; nothing on the screen needs looking at.
        settled: true,
        ..ToolOutput::text(said)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_every_file_and_its_new_name() {
        let args = json!({ "files": [
            { "path": "/a/IMG_1.jpg", "name": "beach.jpg" },
            { "path": "/a/IMG_2.jpg", "name": "dinner.jpg" }
        ]});
        let spec = register();
        assert_eq!(
            (spec.summarize)(&args),
            "Rename IMG_1.jpg \u{2192} beach.jpg, IMG_2.jpg \u{2192} dinner.jpg"
        );
        for bad in [
            json!({}),
            json!({ "files": [] }),
            json!({ "files": [{ "path": "a" }] }),
        ] {
            assert!(changes(&bad).is_err());
        }
    }
}
