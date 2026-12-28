// Draws anything over any app, for the user to see: shapes, lines, writing and pictures.
use dendri_core::tr;
use std::time::Instant;

use serde_json::{json, Value};

use crate::drawing::{self, shapes::SHAPES, Board, Drawing};
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec, CONTROL};
use crate::AgentError;

const TOOL: &str = "draw";
/// Most drawings one call may make.
const MOST_ITEMS: usize = 60;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Draw on the user's screen, over any app: shapes, lines, freehand curves, \
            text and pictures, in any color, thickness and size, several in one call. Use it to \
            point at something, explain, teach, or because the user asked for a drawing. To \
            explain what is on the screen there are also a spotlight, a marker, numbered steps, \
            an enlarged view, brackets and measuring lines; for a diagram, give shapes a `name` \
            and words `inside`, and join them with arrows or connectors by `from` and `to`. \
            Coordinates are in the last screenshot's pixels; to mark a listed control, pass its \
            number as `control` and the drawing lands exactly on it. Only the user sees it: it \
            is not in your screenshots and changes nothing on the computer. A drawing leaves \
            after a while or when what is under it moves, unless `keep` is true. The answer \
            names each drawing, for `change_drawing` and `erase_drawing`.",
        kind: ToolKind::Show,
        schema,
        summarize,
        mark: None,
        run,
    }
}

fn schema() -> Value {
    let names: Vec<&str> = SHAPES.iter().map(|shape| shape.name).collect();
    let shapes: Vec<String> = SHAPES
        .iter()
        .map(|shape| format!("{}: {}", shape.name, shape.takes()))
        .collect();
    let mut properties = drawing::style_schema();
    let places = json!({
        "shape": { "type": "string", "enum": names, "description": format!("What to draw and the places it takes. {}.", shapes.join("; ")) },
        CONTROL: { "type": "string", "description": "Attach to this control from the last screenshot's list, by number or by its name: a shape goes around it, an arrow points at it, text and pictures sit beside it. No x and y needed." },
        "x": { "type": "number", "description": "Left edge, or where a line starts" },
        "y": { "type": "number", "description": "Top edge, or where a line starts" },
        "width": { "type": "number", "exclusiveMinimum": 0 },
        "height": { "type": "number", "exclusiveMinimum": 0 },
        "to_x": { "type": "number", "description": "Where a line or arrow ends" },
        "to_y": { "type": "number", "description": "Where a line or arrow ends" },
        "from": { "type": ["string", "integer"], "description": "Start a line at this: the name of a drawing, also one earlier in this call, or a listed control. The line stays joined when the drawing moves." },
        "to": { "type": ["string", "integer"], "description": "End a line at this, in the same way" },
        "times": { "type": "number", "description": "How many times as large a zoom shows its part of the screen: 2 when left out. It sits where there is room, or at to_x, to_y." },
        "points": { "type": "string", "description": "Points as \"x,y x,y x,y\"" },
        "path": { "type": "string", "description": "SVG path data for any other outline or freehand drawing, such as \"M10 80 C40 10 65 10 95 80\". In screenshot pixels, or in any units when x, y, width and height say where it fits." },
        "file": { "type": "string", "description": "A picture on this computer: its full path, or its name in Pictures, Downloads, Desktop or Documents" },
        "name": { "type": "string", "description": "What to call this drawing later, such as \"route\"" },
    });
    if let Value::Object(places) = places {
        properties.extend(places);
    }
    json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "minItems": 1,
                "maxItems": MOST_ITEMS,
                "description": "The drawings, in the order they are drawn",
                "items": { "type": "object", "properties": properties, "required": ["shape"] }
            },
            "keep": { "type": "boolean", "description": "Leave these on the screen until they are erased" },
            "seconds": { "type": "number", "description": "How long these stay, when the user asks for a time" },
            "group": { "type": "string", "description": "A name for all of these together, to change or erase them in one go" },
            "clear_first": { "type": "boolean", "description": "Erase what is drawn now before drawing these" }
        },
        "required": ["items"]
    })
}

/// The drawings a call asks for. Models sometimes send one without the list around it.
fn items(args: &Value) -> Vec<&Value> {
    match args.get("items") {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(item @ Value::Object(_)) => vec![item],
        _ if args.get("shape").is_some() => vec![args],
        _ => Vec::new(),
    }
}

fn summarize(args: &Value) -> String {
    let words = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let items = items(args);
    let [item] = items.as_slice() else {
        return tr!("Draw {} things on the screen", items.len());
    };
    let shape = words(item, "shape")
        .unwrap_or_else(|| "something".to_owned())
        .replace('_', " ");
    match (words(item, "text"), shape.as_str()) {
        (Some(text), "text") => tr!("Write: {}", text),
        (Some(text), _) => tr!("Draw {}: {}", shape, text),
        (None, _) => match words(item, "color") {
            Some(color) => tr!("Draw {} in {}", shape, color),
            None => tr!("Draw {}", shape),
        },
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let wrong = |detail: String| AgentError::BadArguments {
        tool: TOOL.to_owned(),
        detail,
    };
    if !context.board.can_show() {
        return Err(AgentError::NothingShown);
    }
    let items = items(args);
    if items.is_empty() {
        return Err(wrong("`items` must list at least one drawing".to_owned()));
    }
    if items.len() > MOST_ITEMS {
        return Err(wrong(format!(
            "draw at most {MOST_ITEMS} things in one call"
        )));
    }
    let mut drawings = context.read_drawings(TOOL, &items)?;
    for drawing in &mut drawings {
        drawing::read_stay(args, drawing).map_err(wrong)?;
        if drawing.group.is_empty() {
            drawing::read_group(args, drawing);
        }
    }
    let now = Instant::now();
    if args.get("clear_first").and_then(Value::as_bool) == Some(true) {
        context.board.erase_all(now);
    }
    let names: Vec<String> = put_up(&context.board, drawings, now)
        .into_iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    Ok(ToolOutput::text(format!(
        "On the user's screen now: {}.",
        names.join(", ")
    )))
}

/** Puts drawings on the board in order and returns the names they got there. A
line that joins one of them keeps joining it under its new name. */
fn put_up(board: &Board, drawings: Vec<Drawing>, now: Instant) -> Vec<String> {
    let mut renamed: Vec<(String, String)> = Vec::new();
    let mut names = Vec::with_capacity(drawings.len());
    for mut drawing in drawings {
        if let Some(link) = &mut drawing.link {
            for (old, new) in &renamed {
                link.rename(old, new);
            }
        }
        let asked = drawing.name.clone();
        let name = board.add(drawing, now);
        renamed.retain(|(old, _)| !old.eq_ignore_ascii_case(&asked));
        renamed.push((asked, name.clone()));
        names.push(name);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_told_in_a_few_words() {
        let cases = [
            (
                json!({ "items": [{ "shape": "curved_arrow", "color": "red" }] }),
                "Draw curved arrow in red",
            ),
            (
                json!({ "shape": "text", "text": " Save here " }),
                "Write: Save here",
            ),
            (
                json!({ "items": { "shape": "circle", "text": "Save" } }),
                "Draw circle: Save",
            ),
            (
                json!({ "items": [{}, {}, {}] }),
                "Draw 3 things on the screen",
            ),
        ];
        for (args, words) in cases {
            assert_eq!(summarize(&args), words);
        }
    }

    #[test]
    fn every_shape_is_offered_with_what_it_takes() {
        let text = schema().to_string();
        for shape in SHAPES {
            assert!(
                text.contains(&format!("{}: ", shape.name)),
                "{}",
                shape.name
            );
        }
    }

    #[test]
    fn a_line_keeps_joining_a_drawing_that_got_a_number() {
        use crate::drawing::{End, Figure, Line, Link};
        let board = Board::new(true);
        let now = Instant::now();
        let plain = |name: &str| {
            let points = vec![[0.0, 0.0], [10.0, 10.0]];
            let line = Line {
                points,
                ..Line::default()
            };
            Drawing::new(name, Figure::Lines(vec![line]))
        };
        board.add(plain("box"), now);
        let mut joining = plain("arrow");
        joining.link = Some(Link {
            shape: "arrow",
            from: End::Drawing("box".into()),
            to: End::Place([90.0, 0.0, 90.0, 0.0]),
            gap: 0.0,
        });
        let names = put_up(&board, vec![plain("box"), joining], now);
        assert_eq!(names, ["box 2", "arrow"]);
        let second = std::time::Duration::from_secs(1);
        let shown = board.on_screen(now, second, second, false);
        let link = shown[2].drawing.link.as_ref().expect("the arrow is joined");
        assert!(link.joins("box 2") && !link.joins("box"));
    }
}
