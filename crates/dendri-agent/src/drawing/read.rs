/*!
    Turns what a model asks to draw into drawings in screen pixels. Models
    write coordinates in the last screenshot's pixels, name colors, and may
    attach a drawing to a listed control instead of giving a place.
*/

use std::sync::Arc;

use dendri_core::Rgba;
use dendri_desktop::controls::{Control, Controls};
use dendri_desktop::ScreenRect;
use kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use serde_json::{json, Map, Value};

use super::shapes::{self, Build, Heads, MOST_POINTS};
use super::{color, picture, Backdrop, Drawing, Figure, Style};
use crate::tool::CONTROL;

/// Longest text of one drawing, in characters.
pub const LONGEST_TEXT: usize = 600;
/// Longest SVG path data taken, in characters.
const LONGEST_PATH: usize = 60_000;
/// Space kept between a control and what is drawn around or beside it, in points.
const CONTROL_GAP: f64 = 6.0;
/// Length of an arrow that points at a control when no start is given, in points.
const ARROW_REACH: f64 = 110.0;
/// How far off the display a point may be, in display sizes, before it is pulled back.
const OFF_SCREEN: f64 = 1.0;
/// A fill is see-through by default, so what is under it still shows.
const FILL_OPACITY: f64 = 0.3;
/// A picture with no size given takes at most this share of the display.
const PICTURE_SHARE: f64 = 0.35;
/// Thinnest and thickest line, in points.
const THICKNESS: (f64, f64) = (0.5, 80.0);
/// Smallest and largest text, in points.
const TEXT_SIZE: (f64, f64) = (6.0, 240.0);
/// Shortest and longest time a drawing stays when a number of seconds is given.
const SECONDS: (f64, f64) = (1.0, 3600.0);
/// Smallest and largest resize of a drawing in one change.
const SCALE: (f64, f64) = (0.05, 20.0);

/// The screen as the model last saw it: how its pixels map to the real ones.
pub struct Surface<'a> {
    pub display: ScreenRect,
    /// Screen pixels per screenshot pixel.
    pub ratio: f64,
    /// Screen pixels per point on this display.
    pub scale: f64,
    pub controls: &'a Controls,
}

impl Surface<'_> {
    fn area(&self) -> Rect {
        let ScreenRect {
            x,
            y,
            width,
            height,
        } = self.display;
        Rect::new(
            f64::from(x),
            f64::from(y),
            f64::from(x) + f64::from(width),
            f64::from(y) + f64::from(height),
        )
    }

    /// A screenshot point in screen pixels, pulled back when it is far off the display.
    fn to_screen(&self, point: Point) -> Point {
        let area = self.area();
        let slack = Vec2::new(area.width() * OFF_SCREEN, area.height() * OFF_SCREEN);
        Point::new(
            (area.x0 + point.x * self.ratio).clamp(area.x0 - slack.x, area.x1 + slack.x),
            (area.y0 + point.y * self.ratio).clamp(area.y0 - slack.y, area.y1 + slack.y),
        )
    }

    fn control(&self, given: &Value) -> Result<&Control, String> {
        let number = whole_number(given);
        let found = match number {
            Some(number) => number
                .checked_sub(1)
                .and_then(|index| self.controls.list.get(index)),
            None => given
                .as_str()
                .and_then(|name| best_named(&self.controls.list, name)),
        };
        found.ok_or_else(|| {
            format!(
                "there is no control {given} in the last list; take a screenshot for a fresh one, or give x and y"
            )
        })
    }
}

fn whole_number(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .and_then(|number| usize::try_from(number).ok())
}

/// The control whose name fits `wanted` best: the same words first, then the shortest that holds them.
fn best_named<'a>(controls: &'a [Control], wanted: &str) -> Option<&'a Control> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    controls
        .iter()
        .find(|control| control.name.to_lowercase() == wanted)
        .or_else(|| {
            controls
                .iter()
                .filter(|control| control.name.to_lowercase().contains(&wanted))
                .min_by_key(|control| control.name.len())
        })
}

/// One drawing as the model wrote it, with the lookups every shape shares.
struct Item<'a> {
    fields: &'a Value,
    surface: &'a Surface<'a>,
}

impl Item<'_> {
    fn number(&self, key: &str) -> Result<Option<f64>, String> {
        number(self.fields, key)
    }

    fn text(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    }

    /// The control this drawing is attached to, if it names one.
    fn control(&self) -> Result<Option<Rect>, String> {
        let Some(given) = self.fields.get(CONTROL).filter(|given| !given.is_null()) else {
            return Ok(None);
        };
        if given.as_str().is_some_and(|name| name.trim().is_empty()) {
            return Ok(None);
        }
        let area = self.surface.control(given)?.rect;
        let left = f64::from(area.x);
        let top = f64::from(area.y);
        Ok(Some(Rect::new(
            left,
            top,
            left + f64::from(area.width),
            top + f64::from(area.height),
        )))
    }

    /// The point at two keys in screen pixels, when both are given.
    fn point(&self, x: &str, y: &str) -> Result<Option<Point>, String> {
        Ok(match (self.number(x)?, self.number(y)?) {
            (Some(x), Some(y)) => Some(self.surface.to_screen(Point::new(x, y))),
            _ => None,
        })
    }

    fn gap(&self) -> f64 {
        CONTROL_GAP * self.surface.scale
    }

    /// The box this drawing fits: around its control, or from its place and size.
    fn area(&self) -> Result<Option<Rect>, String> {
        if let Some(control) = self.control()? {
            return Ok(Some(control.inflate(self.gap(), self.gap())));
        }
        let (Some(at), Some(width), Some(height)) = (
            self.point("x", "y")?,
            self.number("width")?,
            self.number("height")?,
        ) else {
            return Ok(None);
        };
        if !(width > 0.0 && height > 0.0) {
            return Err("`width` and `height` must be above 0".to_owned());
        }
        let area = self.surface.area();
        let size = Vec2::new(
            (width * self.surface.ratio).min(area.width() * 2.0),
            (height * self.surface.ratio).min(area.height() * 2.0),
        );
        Ok(Some(Rect::from_points(at, at + size)))
    }

    fn needs(&self, what: &str) -> String {
        format!("`{}` needs {what}", self.text("shape"))
    }

    fn figure(&self, build: Build) -> Result<Figure, String> {
        let lines = match build {
            Build::Around(outline) => {
                let area = self
                    .area()?
                    .ok_or_else(|| self.needs("x, y, width and height, or a `control`"))?;
                shapes::flatten(&outline(area), Heads::None)
            }
            Build::Between(outline, heads) => {
                let (from, to) = self.ends()?;
                shapes::flatten(&outline(from, to), heads)
            }
            Build::Through(outline) => {
                let points = self.points()?;
                shapes::flatten(&outline(&points), Heads::None)
            }
            Build::Path => shapes::flatten(&self.path()?, Heads::None),
            Build::Text => return self.words(),
            Build::Picture => return self.picture(),
        };
        let first = lines.first().and_then(|line| line.points.first());
        if lines
            .iter()
            .flat_map(|line| &line.points)
            .all(|point| Some(point) == first)
        {
            return Err(self.needs("at least two different points"));
        }
        Ok(Figure::Lines(lines))
    }

    /// Where a line starts and ends. Pointing at a control needs no coordinates.
    fn ends(&self) -> Result<(Point, Point), String> {
        let start = self.point("x", "y")?;
        if let Some(control) = self.control()? {
            let target = control.inflate(self.gap(), self.gap());
            let start = start.unwrap_or_else(|| {
                let reach = ARROW_REACH * self.surface.scale;
                open_side(target, self.surface.area(), Vec2::new(reach, reach)).0
            });
            return Ok((start, nearest(target, start)));
        }
        let end = self.point("to_x", "to_y")?;
        start
            .zip(end)
            .ok_or_else(|| self.needs("x, y, to_x and to_y, or a `control` to point at"))
    }

    fn points(&self) -> Result<Vec<Point>, String> {
        let given = self
            .fields
            .get("points")
            .ok_or_else(|| self.needs("`points`"))?;
        let mut numbers = Vec::new();
        collect_numbers(given, &mut numbers)
            .map_err(|()| self.needs("`points` as \"x,y x,y x,y\""))?;
        if numbers.len() < 4 || numbers.len() % 2 != 0 {
            return Err(self.needs("at least two points, each an x and a y"));
        }
        Ok(numbers
            .chunks(2)
            .take(MOST_POINTS)
            .map(|pair| self.surface.to_screen(Point::new(pair[0], pair[1])))
            .collect())
    }

    /** SVG path data in screenshot pixels, or, when a place and size or a
    control is given, in any units and fitted into that box. */
    fn path(&self) -> Result<BezPath, String> {
        let data = self.text("path");
        if data.is_empty() {
            return Err(self.needs("`path`, SVG path data such as \"M10 10 L90 90\""));
        }
        if data.len() > LONGEST_PATH {
            return Err("the path is too long; use fewer points".to_owned());
        }
        let path = BezPath::from_svg(data)
            .map_err(|error| format!("the path could not be read: {error}"))?;
        if !path.is_finite() {
            return Err("the path has numbers that are too large".to_owned());
        }
        let Some(area) = self.area()? else {
            let display = self.surface.area();
            return Ok(Affine::translate(display.origin().to_vec2())
                * Affine::scale(self.surface.ratio)
                * path);
        };
        let bounds = path.bounding_box();
        let longest = bounds.width().max(bounds.height());
        if longest <= f64::EPSILON {
            return Err(self.needs("a path that goes somewhere"));
        }
        // The path keeps its own proportions and sits in the middle of the box.
        let fit = (area.width() / bounds.width().max(longest * 1e-6))
            .min(area.height() / bounds.height().max(longest * 1e-6));
        Ok(Affine::translate(area.center().to_vec2())
            * Affine::scale(fit)
            * Affine::translate(-bounds.center().to_vec2())
            * path)
    }

    fn words(&self) -> Result<Figure, String> {
        let text = clipped(self.text("text"));
        if text.is_empty() {
            return Err(self.needs("`text`"));
        }
        let mut measured = Drawing::new(
            "",
            Figure::Text {
                at: [0.0, 0.0],
                text: text.clone(),
            },
        );
        measured.scale = self.surface.scale as f32;
        measured.style.text_size = limited(self.fields, "text_size", TEXT_SIZE)?;
        let [_, _, width, height] = measured.bounds();
        let at = self.beside_or_at(Vec2::new(f64::from(width), f64::from(height)))?;
        Ok(Figure::Text {
            at: [at.x as f32, at.y as f32],
            text,
        })
    }

    /// The place given, or a free side of the control for something of `size` pixels.
    fn beside_or_at(&self, size: Vec2) -> Result<Point, String> {
        if let Some(at) = self.point("x", "y")? {
            return Ok(at);
        }
        let control = self
            .control()?
            .ok_or_else(|| self.needs("x and y, or a `control` to sit beside"))?;
        let target = control.inflate(self.gap(), self.gap());
        Ok(open_side(target, self.surface.area(), size).1)
    }

    fn picture(&self) -> Result<Figure, String> {
        let display = self.surface.area();
        let longest = display.width().max(display.height()) as u32;
        let opened = picture::open(self.text("file"), longest)?;
        let natural = Vec2::new(f64::from(opened.width), f64::from(opened.height));
        let given = (self.number("width")?, self.number("height")?);
        if [given.0, given.1]
            .into_iter()
            .flatten()
            .any(|side| side <= 0.0)
        {
            return Err("`width` and `height` must be above 0".to_owned());
        }
        let ratio = self.surface.ratio;
        let fit = match given {
            (Some(width), Some(height)) => {
                (width * ratio / natural.x).min(height * ratio / natural.y)
            }
            (Some(width), None) => width * ratio / natural.x,
            (None, Some(height)) => height * ratio / natural.y,
            (None, None) => (display.width() * PICTURE_SHARE / natural.x)
                .min(display.height() * PICTURE_SHARE / natural.y)
                .min(1.0),
        };
        let size = natural * fit;
        let at = self.beside_or_at(size)?;
        Ok(Figure::Picture {
            top_left: [at.x as f32, at.y as f32],
            size: [size.x as f32, size.y as f32],
            picture: Arc::new(opened),
        })
    }
}

/// Every number in a list of any nesting, or in text such as `10,20 30,40`.
fn collect_numbers(value: &Value, numbers: &mut Vec<f64>) -> Result<(), ()> {
    match value {
        Value::Number(number) => numbers.push(number.as_f64().ok_or(())?),
        Value::String(text) => {
            for piece in
                text.split(|letter: char| letter.is_whitespace() || ",;()[]".contains(letter))
            {
                if !piece.is_empty() {
                    let number: f64 = piece.parse().map_err(|_| ())?;
                    numbers.push(Some(number).filter(|number| number.is_finite()).ok_or(())?);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_numbers(item, numbers)?;
            }
        }
        Value::Object(point) => {
            for key in ["x", "y"] {
                collect_numbers(point.get(key).ok_or(())?, numbers)?;
            }
        }
        Value::Null | Value::Bool(_) => return Err(()),
    }
    Ok(())
}

/// The point of `area` closest to `from`, where an arrow meets it.
fn nearest(area: Rect, from: Point) -> Point {
    let on_edge = Point::new(
        from.x.clamp(area.x0, area.x1),
        from.y.clamp(area.y0, area.y1),
    );
    if on_edge == from {
        // The arrow starts inside, so it points at the middle.
        return area.center();
    }
    // Aim at the middle of the side it comes from, the one further away when it comes from a corner.
    let away = from - on_edge;
    if away.x.abs() >= away.y.abs() {
        Point::new(on_edge.x, area.center().y)
    } else {
        Point::new(area.center().x, on_edge.y)
    }
}

/** The side of `target` with the most room on `display`: a point `size` away
from it for an arrow to come from, and the top left corner of something of
`size` placed there. */
fn open_side(target: Rect, display: Rect, size: Vec2) -> (Point, Point) {
    let middle = target.center();
    let rooms = [
        (display.x1 - target.x1) / display.width(),
        (target.x0 - display.x0) / display.width(),
        (display.y1 - target.y1) / display.height(),
        (target.y0 - display.y0) / display.height(),
    ];
    // Right is preferred when it has room enough; words beside something read best there.
    let side = if display.x1 - target.x1 > size.x * 1.2 {
        0
    } else {
        let best = rooms
            .iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1));
        best.map_or(0, |(index, _)| index)
    };
    let inside = |corner: Point| {
        Point::new(
            corner
                .x
                .clamp(display.x0, (display.x1 - size.x).max(display.x0)),
            corner
                .y
                .clamp(display.y0, (display.y1 - size.y).max(display.y0)),
        )
    };
    match side {
        0 => (
            Point::new(target.x1 + size.x, middle.y - size.y * 0.4),
            inside(Point::new(target.x1, middle.y - size.y / 2.0)),
        ),
        1 => (
            Point::new(target.x0 - size.x, middle.y - size.y * 0.4),
            inside(Point::new(target.x0 - size.x, middle.y - size.y / 2.0)),
        ),
        2 => (
            Point::new(middle.x + size.x * 0.4, target.y1 + size.y),
            inside(Point::new(middle.x - size.x / 2.0, target.y1)),
        ),
        _ => (
            Point::new(middle.x + size.x * 0.4, target.y0 - size.y),
            inside(Point::new(middle.x - size.x / 2.0, target.y0 - size.y)),
        ),
    }
}

fn clipped(text: &str) -> String {
    text.chars().take(LONGEST_TEXT).collect()
}

/// A number that may have been written as text, such as `"12"`.
fn number(fields: &Value, key: &str) -> Result<Option<f64>, String> {
    let Some(value) = fields.get(key).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|number| number.is_finite())
        .map(Some)
        .ok_or_else(|| format!("`{key}` must be a number"))
}

/// A number kept between two limits.
fn limited(fields: &Value, key: &str, (least, most): (f64, f64)) -> Result<Option<f32>, String> {
    Ok(number(fields, key)?.map(|number| number.clamp(least, most) as f32))
}

/// A line asked to have no color: there, but not seen.
const NO_LINE: Rgba = Rgba {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};
/// Words that mean no color at all.
const NO_COLOR: &[&str] = &["none", "transparent", "clear", "no", ""];

fn read_color(fields: &Value, key: &str) -> Result<Option<Option<Rgba>>, String> {
    let Some(text) = fields.get(key).and_then(Value::as_str) else {
        return Ok(None);
    };
    if NO_COLOR.contains(&text.trim().to_lowercase().as_str()) {
        return Ok(Some(None));
    }
    color::parse(text)
        .map(|color| Some(Some(color)))
        .ok_or_else(|| {
            format!("`{key}` must be a color name such as red, or a hex value such as #FF8800; got {text}")
        })
}

/// Applies the looks named in `fields` to `style`, leaving the rest as it was.
fn read_style(fields: &Value, style: &mut Style) -> Result<(), String> {
    if let Some(color) = read_color(fields, "color")? {
        style.color = Some(color.unwrap_or(NO_LINE));
    }
    let fill_opacity = number(fields, "fill_opacity")?;
    if let Some(fill) = read_color(fields, "fill")? {
        style.fill = fill.map(|fill| {
            // A hex value with its own transparency is taken as written.
            if fill.a == u8::MAX || fill_opacity.is_some() {
                faded(fill, fill_opacity.unwrap_or(FILL_OPACITY))
            } else {
                fill
            }
        });
    } else if let (Some(fill), Some(opacity)) = (style.fill, fill_opacity) {
        style.fill = Some(faded(fill, opacity));
    }
    if let Some(thickness) = limited(fields, "thickness", THICKNESS)? {
        style.thickness = Some(thickness);
    }
    if let Some(size) = limited(fields, "text_size", TEXT_SIZE)? {
        style.text_size = Some(size);
    }
    if let Some(opacity) = limited(fields, "opacity", (0.05, 1.0))? {
        style.opacity = opacity;
    }
    if let Some(dashed) = fields.get("dashed").and_then(Value::as_bool) {
        style.dashed = dashed;
    }
    if let Some(background) = read_color(fields, "background")? {
        style.backdrop = background.map_or(Backdrop::Clear, Backdrop::Color);
    }
    Ok(())
}

fn faded(color: Rgba, opacity: f64) -> Rgba {
    Rgba {
        a: (opacity.clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as u8,
        ..color
    }
}

/// How long a drawing stays, when the call says.
pub fn read_stay(fields: &Value, drawing: &mut Drawing) -> Result<(), String> {
    if let Some(keep) = fields.get("keep").and_then(Value::as_bool) {
        drawing.keep = keep;
    }
    if let Some(seconds) = limited(fields, "seconds", SECONDS)? {
        drawing.seconds = Some(seconds);
    }
    Ok(())
}

/// Reads one item of a `draw` call.
pub fn read_item(item: &Value, surface: &Surface<'_>) -> Result<Drawing, String> {
    if !item.is_object() {
        return Err("each item must be an object with a `shape`".to_owned());
    }
    let fields = item;
    let named = fields
        .get("shape")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let shape = shapes::find(named).ok_or_else(|| {
        let known: Vec<&str> = shapes::SHAPES.iter().map(|shape| shape.name).collect();
        format!(
            "there is no shape `{named}`; use one of {}",
            known.join(", ")
        )
    })?;
    let item = Item { fields, surface };
    let mut drawing = Drawing::new(shape.name, item.figure(shape.build)?);
    drawing.scale = surface.scale as f32;
    let name = clipped(item.text("name"));
    if !name.is_empty() {
        drawing.name = name;
    }
    if !matches!(shape.build, Build::Text) {
        drawing.label = clipped(item.text("text"));
    }
    read_style(fields, &mut drawing.style)?;
    read_stay(fields, &mut drawing)?;
    Ok(drawing)
}

/// Applies a `change_drawing` call to a drawing already on the board.
pub fn read_change(fields: &Value, drawing: &mut Drawing, ratio: f64) -> Result<(), String> {
    read_style(fields, &mut drawing.style)?;
    read_stay(fields, drawing)?;
    if let Some(text) = fields.get("text").and_then(Value::as_str) {
        let new = clipped(text.trim());
        match &mut drawing.figure {
            Figure::Text { text, .. } if !new.is_empty() => *text = new,
            Figure::Text { .. } => return Err("text cannot be empty; erase it instead".to_owned()),
            _ => drawing.label = new,
        }
    }
    if let Some(scale) = limited(fields, "scale", SCALE)? {
        drawing.grow(scale);
        // Lines get bolder with the shape, or a grown arrow would look thin.
        drawing.style.thickness = drawing.style.thickness.map(|thickness| {
            (thickness * scale.sqrt()).clamp(THICKNESS.0 as f32, THICKNESS.1 as f32)
        });
    }
    let across = number(fields, "move_x")?.unwrap_or_default() * ratio;
    let down = number(fields, "move_y")?.unwrap_or_default() * ratio;
    if across != 0.0 || down != 0.0 {
        drawing.shift([across as f32, down as f32]);
    }
    Ok(())
}

/// The schema entries for a drawing's looks, shared by `draw` and `change_drawing`.
pub fn style_schema() -> Map<String, Value> {
    let entries = json!({
        "color": { "type": "string", "description": "Line or text color: any CSS color name such as red or light blue, or hex such as #FF8800. Leave out for the user's own drawing color." },
        "fill": { "type": "string", "description": "Color inside a closed shape. See-through unless fill_opacity says otherwise. none for empty." },
        "fill_opacity": { "type": "number", "minimum": 0, "maximum": 1, "description": "1 hides what is under the fill" },
        "thickness": { "type": "number", "description": "Line thickness in points: 2 is thin, 4 normal, 10 thick" },
        "dashed": { "type": "boolean" },
        "text_size": { "type": "number", "description": "Text height in points: 13 is small, 18 normal, 40 a headline" },
        "background": { "type": "string", "description": "Color behind text, or none for bare letters" },
        "opacity": { "type": "number", "minimum": 0.05, "maximum": 1 },
        "text": { "type": "string", "maxLength": LONGEST_TEXT, "description": "The words of a text, or a label beside any other shape" }
    });
    match entries {
        Value::Object(entries) => entries,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendri_desktop::controls::Handle;

    fn controls() -> Controls {
        let control = |name: &str, x: i32, y: i32| Control {
            role: "button",
            name: name.into(),
            rect: ScreenRect {
                x,
                y,
                width: 100,
                height: 40,
            },
            enabled: true,
            handle: Handle::default(),
        };
        Controls {
            window: "Notes".into(),
            list: vec![
                control("Save as copy", 400, 300),
                control("Save", 1_800, 20),
                control("", 10, 10),
            ],
            left_out: 0,
        }
    }

    fn surface(controls: &Controls) -> Surface<'_> {
        Surface {
            display: ScreenRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            ratio: 2.0,
            scale: 1.0,
            controls,
        }
    }

    fn read(item: Value) -> Result<Drawing, String> {
        read_item(&item, &surface(&controls()))
    }

    fn change(drawing: &mut Drawing, fields: Value) -> Result<(), String> {
        read_change(&fields, drawing, 2.0)
    }

    #[test]
    fn a_shape_lands_where_the_screenshot_says_with_its_own_looks() {
        let drawing = read(json!({
            "shape": "circle", "x": 100, "y": "50", "width": 40, "height": 20,
            "color": "light blue", "fill": "red", "thickness": 500, "text": "Here"
        }))
        .expect("a circle");
        let [left, top, right, bottom] = drawing.bounds();
        assert!((left - 200.0).abs() < 1.0 && (top - 100.0).abs() < 1.0);
        assert!((right - 280.0).abs() < 1.0 && (bottom - 140.0).abs() < 1.0);
        assert_eq!(drawing.style.color, color::parse("lightblue"));
        assert_eq!(drawing.style.fill.map(|fill| fill.a), Some(77));
        assert_eq!(drawing.style.thickness, Some(80.0));
        assert_eq!(drawing.label, "Here");
        assert_eq!(drawing.name, "circle");
        assert!(!drawing.keep);
    }

    #[test]
    fn a_control_is_named_by_number_or_by_words() {
        for given in [json!(2), json!("2"), json!("save"), json!("Save")] {
            let drawing = read(json!({ "shape": "box", "control": given })).expect("a box");
            assert_eq!(drawing.bounds(), [1794.0, 14.0, 1906.0, 66.0], "{given}");
        }
        let missing = read(json!({ "shape": "box", "control": 9 })).expect_err("no control 9");
        assert!(missing.contains("no control 9"), "{missing}");
        assert!(read(json!({ "shape": "box", "control": "Print" })).is_err());
    }

    #[test]
    fn an_arrow_finds_its_own_way_to_a_control_and_stops_at_its_edge() {
        let drawing = read(json!({ "shape": "arrow", "control": 1 })).expect("an arrow");
        let Figure::Lines(lines) = &drawing.figure else {
            panic!("an arrow is made of lines");
        };
        let tip = lines[0].points.last().copied().expect("a tip");
        assert_eq!(tip, [506.0, 320.0]);
        assert!(
            lines[0].points[0][0] > tip[0],
            "it comes from the roomy side"
        );
        // Save sits in the top right corner, so the arrow comes from below.
        let below = read(json!({ "shape": "arrow", "control": "Save" })).expect("an arrow");
        assert!(below.start()[1] > 66.0 && below.start()[0] < 1_920.0);
        let given = read(json!({ "shape": "arrow", "control": 1, "x": 225, "y": 10 }))
            .expect("an arrow from above");
        assert_eq!(given.start(), [450.0, 20.0]);
    }

    #[test]
    fn points_come_as_text_or_lists() {
        let forms = [
            json!("10,10 20,30 40,5"),
            json!([[10, 10], [20, 30], [40, 5]]),
            json!([{ "x": 10, "y": 10 }, { "x": 20, "y": 30 }, { "x": 40, "y": 5 }]),
        ];
        for points in forms {
            let drawing = read(json!({ "shape": "polygon", "points": points })).expect("a polygon");
            assert_eq!(drawing.bounds(), [20.0, 10.0, 80.0, 60.0]);
        }
        for bad in [
            json!("10,10"),
            json!("a b"),
            json!([1, 2, 3]),
            json!("inf,1 2,3"),
            json!(true),
        ] {
            assert!(
                read(json!({ "shape": "curve", "points": bad })).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_path_is_drawn_in_place_or_fitted_to_a_box() {
        let placed = read(json!({ "shape": "path", "path": "M10 10 L60 10 L60 40 Z" }))
            .expect("a path in screenshot pixels");
        assert_eq!(placed.bounds(), [20.0, 20.0, 120.0, 80.0]);
        let fitted = read(json!({
            "shape": "path", "path": "M0 0 L1000 0 L1000 1000",
            "x": 100, "y": 100, "width": 50, "height": 200
        }))
        .expect("a fitted path");
        // As wide as the box, still square, in the middle of its height.
        assert_eq!(fitted.bounds(), [200.0, 350.0, 300.0, 450.0]);
        for bad in ["", "hello", "M0 0", "M0 0 L0 0"] {
            assert!(
                read(json!({ "shape": "path", "path": bad })).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn words_sit_beside_their_control_and_stay_on_screen() {
        let beside = read(json!({ "shape": "text", "text": "Press this", "control": 1 }))
            .expect("text beside a control");
        assert!(beside.bounds()[0] >= 506.0);
        let edge = read(
            json!({ "shape": "text", "text": "Press this", "control": "Save", "text_size": 30 }),
        )
        .expect("text beside a control at the edge");
        let [left, top, right, _] = edge.bounds();
        assert!(left >= 0.0 && right <= 1920.0, "{left} to {right}");
        assert!(
            top >= 66.0,
            "below the control, which has no room beside it"
        );
        assert!(read(json!({ "shape": "text", "x": 1, "y": 1 })).is_err());
    }

    #[test]
    fn mistakes_are_explained() {
        let cases = [
            (json!({ "shape": "blob" }), "there is no shape `blob`"),
            (
                json!({ "shape": "box", "x": 1 }),
                "needs x, y, width and height",
            ),
            (
                json!({ "shape": "box", "x": 1, "y": 1, "width": 0, "height": 4 }),
                "above 0",
            ),
            (json!({ "shape": "arrow", "x": 1, "y": 1 }), "to_x and to_y"),
            (
                json!({ "shape": "arrow", "x": 1, "y": 1, "to_x": 1, "to_y": 1 }),
                "different points",
            ),
            (
                json!({ "shape": "box", "x": "left" }),
                "`x` must be a number",
            ),
            (
                json!({ "shape": "text", "text": "a", "x": 1, "y": 1, "color": "blurple" }),
                "color name",
            ),
            (
                json!({ "shape": "image", "file": "http://a/b.png", "x": 1, "y": 1 }),
                "only local",
            ),
            (json!("box"), "must be an object"),
        ];
        for (item, words) in cases {
            let problem = read(item.clone()).expect_err("a mistake");
            assert!(problem.contains(words), "{item}: {problem}");
        }
    }

    #[test]
    fn far_off_points_are_pulled_back() {
        let drawing = read(json!({ "shape": "line", "x": -1e12, "y": 5, "to_x": 1e12, "to_y": 5 }))
            .expect("a line");
        assert_eq!(drawing.bounds(), [-1920.0, 10.0, 3840.0, 10.0]);
    }

    #[test]
    fn changes_touch_only_what_they_name() {
        let mut drawing = read(json!({
            "shape": "box", "x": 0, "y": 0, "width": 50, "height": 50, "color": "red", "thickness": 4
        }))
        .expect("a box");
        change(&mut drawing, json!({ "scale": 4, "keep": true })).expect("it grows");
        assert_eq!(drawing.bounds(), [-150.0, -150.0, 250.0, 250.0]);
        assert_eq!(drawing.style.thickness, Some(8.0));
        assert_eq!(drawing.style.color, color::parse("red"));
        assert!(drawing.keep);
        change(&mut drawing, json!({ "fill": "blue", "move_x": 10 })).expect("it is filled");
        assert_eq!(drawing.bounds()[0], -130.0);
        assert_eq!(drawing.style.fill.map(|fill| fill.a), Some(77));
        change(&mut drawing, json!({ "fill_opacity": 1 })).expect("the fill covers");
        assert_eq!(drawing.style.fill.map(|fill| fill.a), Some(255));
        change(&mut drawing, json!({ "fill": "none", "color": "none" })).expect("cleared");
        assert_eq!(
            (drawing.style.fill, drawing.style.color),
            (None, Some(NO_LINE))
        );
    }

    #[test]
    fn a_text_drawing_can_be_reworded_but_not_emptied() {
        let mut words =
            read(json!({ "shape": "text", "text": "Hi", "x": 1, "y": 1 })).expect("text");
        change(&mut words, json!({ "text": "Hello", "background": "none" })).expect("reworded");
        assert_eq!(words.style.backdrop, Backdrop::Clear);
        assert!(matches!(&words.figure, Figure::Text { text, .. } if text == "Hello"));
        assert!(change(&mut words, json!({ "text": " " })).is_err());
    }
}
