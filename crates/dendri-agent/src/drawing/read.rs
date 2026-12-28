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

use super::link::{End, Link};
use super::shapes::{self, Build, Heads, MOST_POINTS};
use super::{color, middle_of, picture, Backdrop, Drawing, Figure, Picture, Side, Style};
use crate::tool::CONTROL;

/// Longest text of one drawing, in characters.
pub const LONGEST_TEXT: usize = 600;
/// Longest text inside a shape, in characters.
const LONGEST_INSIDE: usize = 120;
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
/// Space kept between a line and a drawing it joins, in points.
const LINK_GAP: f64 = 5.0;
/// Width of a step's circle when no size is given, in points.
const STEP_SIZE: f64 = 30.0;
/// Depth of a bracket, in points.
const BRACKET_DEPTH: f64 = 18.0;
/// Color and strength of a marker pen when none is named.
const MARKER_COLOR: Rgba = Rgba {
    r: 255,
    g: 214,
    b: 10,
    a: u8::MAX,
};
const MARKER_OPACITY: f64 = 0.42;
/// How dark everything outside a spotlight becomes, and the range a request may ask for.
const SPOTLIGHT_DIM: f32 = 0.6;
const DIM: (f64, f64) = (0.1, 0.95);
/// How many times as large a zoom shows its part of the screen, and the range allowed.
const ZOOM_TIMES: f64 = 2.0;
const TIMES: (f64, f64) = (1.2, 8.0);
/// Most of the display's width or height an enlarged part may take.
const ZOOM_SHARE: f64 = 0.45;

/// The screen as the model last saw it: how its pixels map to the real ones.
pub struct Surface<'a> {
    pub display: ScreenRect,
    /// Screen pixels per screenshot pixel.
    pub ratio: f64,
    /// Screen pixels per point on this display.
    pub scale: f64,
    pub controls: &'a Controls,
    /// A sharp picture of part of the screen, for showing it larger.
    pub look_closer: &'a dyn Fn(ScreenRect) -> Result<Picture, String>,
    /// The box around the drawing with a given name, for lines that join drawings.
    pub drawn: &'a dyn Fn(&str) -> Option<[f32; 4]>,
}

impl Surface<'_> {
    fn area(&self) -> Rect {
        rect_of(self.display)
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

fn rect_of(area: ScreenRect) -> Rect {
    let (left, top) = (f64::from(area.x), f64::from(area.y));
    Rect::new(
        left,
        top,
        left + f64::from(area.width),
        top + f64::from(area.height),
    )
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
        Ok(Some(rect_of(self.surface.control(given)?.rect)))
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

    /// The box a shape that goes around something fits.
    fn boxed(&self) -> Result<Rect, String> {
        self.area()?
            .ok_or_else(|| self.needs("x, y, width and height, or a `control`"))
    }

    fn figure(&self, build: Build) -> Result<Figure, String> {
        let lines = match build {
            Build::Around(outline) | Build::Marker(outline) | Build::Spotlight(outline) => {
                shapes::flatten(&outline(self.boxed()?), Heads::None)
            }
            Build::Beside(outline) => {
                shapes::flatten(&outline(self.strip_beside(self.boxed()?)), Heads::None)
            }
            Build::Between(..) | Build::Measure(_) => {
                let link = self.joined()?;
                link.lines(self.surface.drawn)
                    .ok_or_else(|| self.needs("two places to join"))?
            }
            Build::Through(outline) => {
                let points = self.points()?;
                shapes::flatten(&outline(&points), Heads::None)
            }
            Build::Path => shapes::flatten(&self.path()?, Heads::None),
            Build::Step => shapes::flatten(&self.step()?, Heads::None),
            Build::Text => return self.words(),
            Build::Picture => return self.picture(),
            Build::Zoom => return self.zoomed(),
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

    /** What a line goes between: two things named with `from` and `to`, two
    points, or a control it points at, which needs no coordinates. */
    fn joined(&self) -> Result<Link, String> {
        let shape = shapes::find(self.text("shape")).map_or("line", |shape| shape.name);
        let link = |from: End, to: End| Link {
            shape,
            from,
            to,
            gap: LINK_GAP * self.surface.scale,
        };
        let point = |at: Point| End::Place([at.x, at.y, at.x, at.y]);
        let start = self.point("x", "y")?;
        let end = self.point("to_x", "to_y")?;
        let (from, to) = (self.end("from")?, self.end("to")?);
        let named = from.is_some() || to.is_some();
        if named {
            return from
                .or(start.map(point))
                .zip(to.or(end.map(point)))
                .map(|(from, to)| link(from, to))
                .ok_or_else(|| self.needs("both `from` and `to`, or a place for the other end"));
        }
        if let Some(control) = self.control()? {
            let target = control.inflate(self.gap(), self.gap());
            let start = start.unwrap_or_else(|| {
                let reach = ARROW_REACH * self.surface.scale;
                open_side(target, self.surface.area(), Vec2::new(reach, reach)).0
            });
            return Ok(link(point(start), point(nearest(target, start))));
        }
        start
            .zip(end)
            .map(|(start, end)| link(point(start), point(end)))
            .ok_or_else(|| {
                self.needs("x, y, to_x and to_y, `from` and `to`, or a `control` to point at")
            })
    }

    /// The drawing or control named at `key`: a drawing's name first, then a control.
    fn end(&self, key: &str) -> Result<Option<End>, String> {
        let Some(given) = self.fields.get(key).filter(|given| !given.is_null()) else {
            return Ok(None);
        };
        let name = given.as_str().unwrap_or_default().trim();
        if given.is_string() && name.is_empty() {
            return Ok(None);
        }
        if !name.is_empty() && (self.surface.drawn)(name).is_some() {
            return Ok(Some(End::Drawing(name.to_owned())));
        }
        let control = self.surface.control(given).map_err(|_| {
            format!("`{key}` is {given}, which is neither a drawing nor a listed control")
        })?;
        let area = rect_of(control.rect);
        Ok(Some(End::Place([area.x0, area.y0, area.x1, area.y1])))
    }

    /// The strip a bracket fills: right of a tall box, under a wide one.
    fn strip_beside(&self, area: Rect) -> Rect {
        let depth = BRACKET_DEPTH * self.surface.scale;
        if area.height() >= area.width() {
            Rect::new(area.x1, area.y0, area.x1 + depth, area.y1)
        } else {
            Rect::new(area.x0, area.y1, area.x1, area.y1 + depth)
        }
    }

    /// A circle around the place given, or over the top left corner of the control.
    fn step(&self) -> Result<BezPath, String> {
        let middle = match (self.point("x", "y")?, self.control()?) {
            (Some(at), _) => at,
            (None, Some(control)) => control.origin(),
            (None, None) => return Err(self.needs("x and y of its middle, or a `control`")),
        };
        let size = match self.number("width")? {
            Some(width) if width > 0.0 => width * self.surface.ratio,
            Some(_) => return Err("`width` must be above 0".to_owned()),
            None => STEP_SIZE * self.surface.scale,
        };
        Ok(shapes::ellipse(Rect::from_center_size(
            middle,
            (size, size),
        )))
    }

    /// Part of the screen shown larger, where there is most room beside it or at `to_x`, `to_y`.
    fn zoomed(&self) -> Result<Figure, String> {
        let display = self.surface.area();
        let source = self.boxed()?.intersect(display);
        if source.width() < 1.0 || source.height() < 1.0 {
            return Err(self.needs("a part of the screen in the screenshot"));
        }
        let wanted = number(self.fields, "times")?
            .unwrap_or(ZOOM_TIMES)
            .clamp(TIMES.0, TIMES.1);
        let times = wanted
            .min(display.width() * ZOOM_SHARE / source.width())
            .min(display.height() * ZOOM_SHARE / source.height());
        if times < TIMES.0 {
            return Err("that part is too large to show larger; choose a smaller one".to_owned());
        }
        let size = source.size().to_vec2() * times;
        let at = match self.point("to_x", "to_y")? {
            Some(at) => kept_on(display, at, size),
            None => {
                let apart = ARROW_REACH * self.surface.scale / 2.0;
                open_side(source.inflate(apart, apart), display, size).1
            }
        };
        let picture = (self.surface.look_closer)(ScreenRect {
            x: source.x0.floor() as i32,
            y: source.y0.floor() as i32,
            width: source.width().ceil() as i32,
            height: source.height().ceil() as i32,
        })?;
        Ok(Figure::Picture {
            top_left: [at.x as f32, at.y as f32],
            size: [size.x as f32, size.y as f32],
            picture: Arc::new(picture),
            zoomed_from: Some([
                source.x0 as f32,
                source.y0 as f32,
                source.x1 as f32,
                source.y1 as f32,
            ]),
        })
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
            zoomed_from: None,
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

/// The top left corner nearest to `corner` that keeps something of this size on the display.
fn kept_on(display: Rect, corner: Point, size: Vec2) -> Point {
    Point::new(
        corner
            .x
            .clamp(display.x0, (display.x1 - size.x).max(display.x0)),
        corner
            .y
            .clamp(display.y0, (display.y1 - size.y).max(display.y0)),
    )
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
    let inside = |corner| kept_on(display, corner, size);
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
    let color = read_color(fields, "color")?;
    let fill_opacity = number(fields, "fill_opacity")?;
    if style.marker {
        // A marker pen has no line, so its color is that of its ink.
        if let Some(Some(ink)) = color {
            let strength = style.fill.map_or(MARKER_OPACITY, |fill| {
                f64::from(fill.a) / f64::from(u8::MAX)
            });
            style.fill = Some(faded(ink, fill_opacity.unwrap_or(strength)));
        }
    } else if let Some(color) = color {
        style.color = Some(color.unwrap_or(NO_LINE));
    }
    if let Some(fill) = read_color(fields, "fill")? {
        style.note_fill = false;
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
    if let Some(pulse) = fields.get("pulse").and_then(Value::as_bool) {
        style.pulse = pulse;
    }
    if style.dim.is_some() {
        if let Some(dim) = limited(fields, "dim", DIM)? {
            style.dim = Some(dim);
        }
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

/// How a shape looks before the request says anything about it.
fn usual_style(build: Build) -> Style {
    match build {
        Build::Marker(_) => Style {
            marker: true,
            color: Some(NO_LINE),
            fill: Some(faded(MARKER_COLOR, MARKER_OPACITY)),
            ..Style::default()
        },
        Build::Spotlight(_) => Style {
            color: Some(NO_LINE),
            dim: Some(SPOTLIGHT_DIM),
            ..Style::default()
        },
        _ => Style::default(),
    }
}

/** Where a shape's words go, and what follows from the words inside it: a
closed shape with words gets a solid fill, so they can be read. */
fn place_words(build: Build, fields: &Value, drawing: &mut Drawing) -> Result<(), String> {
    match build {
        Build::Step => {
            drawing.counts = true;
            drawing.label_side = Side::Right;
        }
        Build::Beside(_) => {
            let [left, top, right, bottom] = drawing.bounds();
            drawing.label_side = if bottom - top >= right - left {
                Side::Right
            } else {
                Side::Below
            };
        }
        Build::Measure(_) if drawing.inside.is_empty() => {
            drawing.inside = measured(drawing);
        }
        _ => {}
    }
    let closed =
        matches!(&drawing.figure, Figure::Lines(lines) if lines.iter().any(|line| line.closed));
    if closed && (drawing.counts || !drawing.inside.is_empty()) {
        if fields.get("fill").is_none() {
            drawing.style.note_fill = true;
        } else if number(fields, "fill_opacity")?.is_none() {
            drawing.style.fill = drawing.style.fill.map(|fill| faded(fill, 1.0));
        }
    }
    Ok(())
}

/// How long a measuring line is, in the screen's pixels.
fn measured(drawing: &Drawing) -> String {
    let Figure::Lines(lines) = &drawing.figure else {
        return String::new();
    };
    // The mark at one end comes first, then the line itself.
    let long = lines
        .get(1)
        .map_or(0.0, |line| match line.points.as_slice() {
            [[from_x, from_y], .., [to_x, to_y]] => (to_x - from_x).hypot(to_y - from_y),
            _ => 0.0,
        });
    format!("{} px", long.round())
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
        drawing.inside = inside_words(fields);
    }
    if matches!(shape.build, Build::Between(..) | Build::Measure(_)) {
        // Only a line that joins a drawing has anything to follow.
        drawing.link = Some(item.joined()?).filter(|link| {
            [&link.from, &link.to]
                .into_iter()
                .any(|end| matches!(end, End::Drawing(_)))
        });
    }
    read_group(fields, &mut drawing);
    drawing.style = usual_style(shape.build);
    read_style(fields, &mut drawing.style)?;
    place_words(shape.build, fields, &mut drawing)?;
    read_stay(fields, &mut drawing)?;
    if let Some(degrees) = number(fields, "rotate")? {
        turn(std::slice::from_mut(&mut drawing), degrees);
    }
    Ok(drawing)
}

/// The words in the middle of a shape, which models may give as a number.
fn inside_words(fields: &Value) -> String {
    let words = match fields.get("inside") {
        Some(Value::String(words)) => words.trim().to_owned(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    words.chars().take(LONGEST_INSIDE).collect()
}

/// The group a drawing belongs to, when the call names one.
pub fn read_group(fields: &Value, drawing: &mut Drawing) {
    if let Some(group) = fields.get("group").and_then(Value::as_str) {
        drawing.group = clipped(group.trim());
    }
}

/// Turns drawings around the middle of all of them. One turned by hand joins nothing any more.
fn turn(drawings: &mut [Drawing], degrees: f64) {
    let middle = middle_of(drawings);
    for drawing in drawings {
        drawing.turn((degrees % 360.0) as f32, middle);
        drawing.link = None;
    }
}

/** Applies a `change_drawing` call to drawings already on the board: one, or
all of a group, which grow and turn around the middle they share. */
pub fn read_change(fields: &Value, drawings: &mut [Drawing], ratio: f64) -> Result<(), String> {
    let several = drawings.len() > 1;
    for drawing in drawings.iter_mut() {
        read_style(fields, &mut drawing.style)?;
        read_stay(fields, drawing)?;
        read_group(fields, drawing);
    }
    if let Some(text) = fields.get("text").and_then(Value::as_str) {
        reword(drawings, text.trim())?;
    }
    if fields.get("inside").is_some() {
        let [drawing] = drawings else {
            return Err(ONE_AT_A_TIME.to_owned());
        };
        drawing.inside = inside_words(fields);
    }
    if let Some(scale) = limited(fields, "scale", SCALE)? {
        let middle = middle_of(drawings);
        for drawing in drawings.iter_mut() {
            drawing.grow(scale, middle);
            drawing.link = drawing.link.take().filter(|_| several);
            // Lines get bolder with the shape, or a grown arrow would look thin.
            drawing.style.thickness = drawing.style.thickness.map(|thickness| {
                (thickness * scale.sqrt()).clamp(THICKNESS.0 as f32, THICKNESS.1 as f32)
            });
        }
    }
    if let Some(degrees) = number(fields, "rotate")? {
        turn(drawings, degrees);
    }
    let across = number(fields, "move_x")?.unwrap_or_default() * ratio;
    let down = number(fields, "move_y")?.unwrap_or_default() * ratio;
    if across != 0.0 || down != 0.0 {
        for drawing in drawings {
            drawing.shift([across as f32, down as f32]);
            drawing.link = drawing.link.take().filter(|_| several);
        }
    }
    Ok(())
}

const ONE_AT_A_TIME: &str = "words are changed one drawing at a time; name one of the group";

fn reword(drawings: &mut [Drawing], words: &str) -> Result<(), String> {
    let [drawing] = drawings else {
        return Err(ONE_AT_A_TIME.to_owned());
    };
    let new = clipped(words);
    match &mut drawing.figure {
        Figure::Text { text, .. } if !new.is_empty() => *text = new,
        Figure::Text { .. } => return Err("text cannot be empty; erase it instead".to_owned()),
        _ => drawing.label = new,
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
        "text": { "type": "string", "maxLength": LONGEST_TEXT, "description": "The words of a text, or a label beside any other shape" },
        "inside": { "type": "string", "maxLength": LONGEST_INSIDE, "description": "A few words in the middle of a shape, which is then filled so they can be read, or on the middle of a line. A step's number, when it should not count by itself." },
        "group": { "type": "string", "description": "A name several drawings share, to change or erase them together" },
        "rotate": { "type": "number", "description": "Degrees to turn it clockwise. Words and pictures stay level." },
        "pulse": { "type": "boolean", "description": "Rings travel out from it for a few seconds, to catch the eye" },
        "dim": { "type": "number", "minimum": DIM.0, "maximum": DIM.1, "description": "How dark a spotlight makes the rest of the screen" }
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

    const SERVER: [f32; 4] = [200.0, 200.0, 400.0, 300.0];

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
            look_closer: &|area| {
                Ok(Picture::solid(
                    area.width as u32,
                    area.height as u32,
                    [9; 4],
                ))
            },
            drawn: &|name| (name == "server").then_some(SERVER),
        }
    }

    fn read(item: Value) -> Result<Drawing, String> {
        read_item(&item, &surface(&controls()))
    }

    fn change(drawing: &mut Drawing, fields: Value) -> Result<(), String> {
        read_change(&fields, std::slice::from_mut(drawing), 2.0)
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

    fn lines(drawing: &Drawing) -> &[super::super::Line] {
        match &drawing.figure {
            Figure::Lines(lines) => lines,
            _ => panic!("{} is not made of lines", drawing.name),
        }
    }

    #[test]
    fn a_line_joins_drawings_controls_and_places() {
        let joined = read(json!({ "shape": "connector", "from": "server", "to": 2 }))
            .expect("a drawing joined to a control");
        // From the server's right side to the control's left one.
        assert_eq!(joined.start(), [405.0, 250.0]);
        assert_eq!(lines(&joined)[0].points.last(), Some(&[1795.0, 40.0]));
        assert!(joined.link.is_some());
        let to_place =
            read(json!({ "shape": "arrow", "from": "server", "to_x": 400, "to_y": 125 }))
                .expect("a drawing joined to a place");
        assert_eq!(to_place.start(), [405.0, 250.0]);
        assert_eq!(lines(&to_place)[0].points.last(), Some(&[800.0, 250.0]));
        let plain = read(json!({ "shape": "arrow", "x": 1, "y": 1, "to_x": 9, "to_y": 9 }))
            .expect("a plain arrow");
        assert_eq!(plain.link, None, "nothing to follow");
        for (item, words) in [
            (
                json!({ "shape": "arrow", "from": "server" }),
                "both `from` and `to`",
            ),
            (
                json!({ "shape": "arrow", "from": "server", "to": "router" }),
                "neither a drawing nor a listed control",
            ),
        ] {
            let problem = read(item).expect_err("an end is missing");
            assert!(problem.contains(words), "{problem}");
        }
    }

    #[test]
    fn a_marker_takes_its_color_as_ink() {
        let mark = json!({ "shape": "marker", "x": 0, "y": 0, "width": 90, "height": 10 });
        let mut plain = read(mark.clone()).expect("a marker");
        assert_eq!(plain.style.color, Some(NO_LINE));
        assert_eq!(plain.style.fill, Some(faded(MARKER_COLOR, MARKER_OPACITY)));
        change(&mut plain, json!({ "color": "red" })).expect("another ink");
        assert_eq!(
            plain.style.fill.map(|fill| (fill.r, fill.g, fill.a)),
            Some((255, 0, 107))
        );
        assert_eq!(plain.style.color, Some(NO_LINE), "still no line");
    }

    #[test]
    fn a_spotlight_dims_the_rest_as_much_as_asked() {
        let spot = read(json!({ "shape": "spotlight", "control": 1 })).expect("a spotlight");
        assert_eq!(spot.style.dim, Some(SPOTLIGHT_DIM));
        assert_eq!(spot.style.color, Some(NO_LINE));
        let dark = read(json!({ "shape": "spotlight", "control": 1, "dim": 7, "color": "red" }))
            .expect("a darker one");
        assert_eq!(dark.style.dim, Some(DIM.1 as f32));
        assert_eq!(dark.style.color, color::parse("red"));
        let plain = read(json!({ "shape": "box", "control": 1, "dim": 0.5 })).expect("a box");
        assert_eq!(plain.style.dim, None, "only a spotlight dims");
    }

    #[test]
    fn words_inside_a_closed_shape_get_something_to_be_read_on() {
        let shape = |more: Value| {
            let mut item = json!({ "shape": "cylinder", "x": 0, "y": 0, "width": 90, "height": 50, "inside": "Orders" });
            for (key, value) in more.as_object().expect("fields") {
                item[key] = value.clone();
            }
            read(item).expect("a cylinder")
        };
        assert!(shape(json!({})).style.note_fill);
        let own = shape(json!({ "fill": "blue" })).style;
        assert_eq!(
            (own.note_fill, own.fill.map(|fill| fill.a)),
            (false, Some(255))
        );
        let faint = shape(json!({ "fill": "blue", "fill_opacity": 0.5 })).style;
        assert_eq!(faint.fill.map(|fill| fill.a), Some(128));
        assert!(!shape(json!({ "fill": "none" })).style.note_fill);
    }

    #[test]
    fn a_step_sits_at_its_spot_with_a_number_of_its_own_or_the_next() {
        let step =
            read(json!({ "shape": "step", "x": 100, "y": 50, "text": "Open it" })).expect("a step");
        assert_eq!(step.bounds(), [185.0, 85.0, 215.0, 115.0]);
        assert!(step.counts && step.inside.is_empty() && step.style.note_fill);
        assert_eq!(
            (step.label.as_str(), step.label_side),
            ("Open it", Side::Right)
        );
        let given = read(json!({ "shape": "step", "control": 1, "inside": 4 })).expect("a step");
        assert_eq!(given.inside, "4");
        assert_eq!(super::super::center_of(given.bounds()), [400.0, 300.0]);
    }

    #[test]
    fn a_measuring_line_says_how_long_it_is_on_the_screen() {
        let line = json!({ "shape": "measure", "x": 10, "y": 10, "to_x": 160, "to_y": 10 });
        assert_eq!(read(line.clone()).expect("a line").inside, "300 px");
        let mut worded = line;
        worded["inside"] = json!("one card");
        assert_eq!(read(worded).expect("a line").inside, "one card");
    }

    #[test]
    fn a_bracket_runs_along_the_longer_side() {
        let tall = read(json!({ "shape": "bracket", "x": 0, "y": 0, "width": 50, "height": 200 }))
            .expect("a bracket");
        assert!(tall.bounds()[0] >= 99.0 && tall.label_side == Side::Right);
        let wide = read(json!({ "shape": "bracket", "x": 0, "y": 0, "width": 200, "height": 50 }))
            .expect("a bracket");
        assert!(wide.bounds()[1] >= 99.0 && wide.label_side == Side::Below);
    }

    #[test]
    fn a_zoom_shows_its_part_larger_beside_it_and_on_the_screen() {
        let zoom = read(
            json!({ "shape": "zoom", "x": 700, "y": 300, "width": 100, "height": 50, "times": 3 }),
        )
        .expect("a zoom");
        let [left, top, right, bottom] = zoom.bounds();
        assert_eq!([right - left, bottom - top], [600.0, 300.0]);
        assert!(right <= 1400.0, "it does not cover what it shows");
        assert!(left >= 0.0 && top >= 0.0 && bottom <= 1080.0);
        assert_eq!(zoom.footprint()[2], 1600.0);
        let placed = read(json!({
            "shape": "zoom", "x": 700, "y": 300, "width": 100, "height": 50, "to_x": 940, "to_y": 20
        }))
        .expect("a zoom put near the edge");
        assert_eq!(placed.bounds(), [1520.0, 40.0, 1920.0, 240.0]);
        let capped = read(
            json!({ "shape": "zoom", "x": 0, "y": 0, "width": 300, "height": 50, "times": 8 }),
        )
        .expect("as large as fits");
        assert!(capped.bounds()[2] - capped.bounds()[0] <= 1920.0 * 0.45 + 1.0);
        let whole = read(json!({ "shape": "zoom", "x": 0, "y": 0, "width": 960, "height": 540 }));
        assert!(whole.expect_err("too large").contains("smaller"));
    }

    #[test]
    fn a_group_grows_and_turns_around_its_own_middle() {
        let mut pair = [0, 100].map(|x| {
            read(json!({ "shape": "box", "x": x, "y": 0, "width": 50, "height": 50 }))
                .expect("a box")
        });
        read_change(&json!({ "scale": 2 }), &mut pair, 2.0).expect("both grow");
        assert_eq!(pair[0].bounds(), [-150.0, -50.0, 50.0, 150.0]);
        assert_eq!(pair[1].bounds(), [250.0, -50.0, 450.0, 150.0]);
        read_change(&json!({ "rotate": 180 }), &mut pair, 2.0).expect("both turn");
        assert!(
            (pair[0].bounds()[0] - 250.0).abs() < 0.1,
            "they swap places"
        );
        let words = read_change(&json!({ "text": "Hi" }), &mut pair, 2.0);
        assert!(words.is_err(), "one label for two drawings");
    }
}
