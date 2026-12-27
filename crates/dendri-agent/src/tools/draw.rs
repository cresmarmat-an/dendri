// Draws anything over any app, for the user to see: shapes, lines, writing and pictures.
use std::time::Instant;

use serde_json::{json, Value};

use crate::drawing::{self, shapes::SHAPES};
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
            point at something, explain, teach, or because the user asked for a drawing. \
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
        CONTROL: { "type": ["integer", "string"], "description": "Attach to this control from the last screenshot's list, by number or by its name: a shape goes around it, an arrow points at it, text and pictures sit beside it. No x and y needed." },
        "x": { "type": "number", "description": "Left edge, or where a line starts" },
        "y": { "type": "number", "description": "Top edge, or where a line starts" },
        "width": { "type": "number", "exclusiveMinimum": 0 },
        "height": { "type": "number", "exclusiveMinimum": 0 },
        "to_x": { "type": "number", "description": "Where a line or arrow ends" },
        "to_y": { "type": "number", "description": "Where a line or arrow ends" },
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
        return format!("Draw {} things on the screen", items.len());
    };
    let shape = words(item, "shape")
        .unwrap_or_else(|| "something".to_owned())
        .replace('_', " ");
    match (words(item, "text"), shape.as_str()) {
        (Some(text), "text") => format!("Write: {text}"),
        (Some(text), _) => format!("Draw {shape}: {text}"),
        (None, _) => match words(item, "color") {
            Some(color) => format!("Draw {shape} in {color}"),
            None => format!("Draw {shape}"),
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
    let surface = context.surface()?;
    let mut drawings = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let mut drawing = drawing::read_item(item, &surface)
            .map_err(|problem| wrong(format!("drawing {}: {problem}", index + 1)))?;
        drawing::read_stay(args, &mut drawing).map_err(wrong)?;
        drawings.push(drawing);
    }
    let now = Instant::now();
    if args.get("clear_first").and_then(Value::as_bool) == Some(true) {
        context.board.erase_all(now);
    }
    let names: Vec<String> = drawings
        .into_iter()
        .map(|drawing| format!("\"{}\"", context.board.add(drawing, now)))
        .collect();
    Ok(ToolOutput::text(format!(
        "On the user's screen now: {}.",
        names.join(", ")
    )))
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
}
