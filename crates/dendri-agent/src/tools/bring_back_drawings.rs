// Puts back what was erased, or what left by itself, last.
use dendri_core::i18n::t;
use std::time::Instant;

use serde_json::json;

use crate::tool::{ToolKind, ToolOutput, ToolSpec};

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "bring_back_drawings",
        description: "Bring back the drawings that left the screen last, all that were erased \
            or left together, such as after \"undo that\" or \"show that again\".",
        kind: ToolKind::Show,
        schema: || json!({ "type": "object", "properties": {} }),
        summarize: |_| t("Bring the drawings back").to_owned(),
        mark: None,
        run: |context, _| {
            let names = context.board.bring_back(Instant::now());
            Ok(ToolOutput::text(if names.is_empty() {
                "There is nothing to bring back.".to_owned()
            } else {
                format!("Back on the screen: {}.", names.join(", "))
            }))
        },
    }
}
