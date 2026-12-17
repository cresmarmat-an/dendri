/*!
    Animated vector icons. Each icon is one file under `icons/` that returns an
    `Icon` from `register()`. Icons are drawn on a 24-unit grid and react to the
    hover, press and active values their button passes in, so every icon can
    move in its own way without the buttons knowing about it.

    Every icon shares one finish: a 1.6 unit line with round ends, a soft
    duotone fill in the accent color that warms up on hover, a springy pop when
    the pointer arrives and a small sink when pressed. Icons only describe their
    shapes; the finish is applied here.
*/

use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

mod catalog {
    include!(concat!(env!("OUT_DIR"), "/icons.rs"));
}

/// Grid every icon is drawn on.
const GRID: f32 = 24.0;
/// Line width in grid units.
const LINE: f32 = 1.6;
/// How much an icon grows on hover, before the spring settles.
const POP: f32 = 0.08;
/// How much an icon shrinks while pressed.
const SINK: f32 = 0.07;
/// Duotone fill strength at rest and how much hover or an active state adds.
const SOFT_REST: f32 = 0.14;
const SOFT_LIVE: f32 = 0.22;
/// Strength of the soft light behind a hovered icon.
const HALO: f32 = 0.16;

/// Everything an icon needs to draw one frame.
#[derive(Debug, Clone, Copy)]
pub struct IconFrame {
    pub rect: Rect,
    pub color: Color32,
    pub accent: Color32,
    /// 0..=1, eased pointer hover.
    pub hover: f32,
    /// 0..=1, eased button press.
    pub press: f32,
    /// 0..=1, eased "on" state such as an open menu or a running task.
    pub active: f32,
    /// Seconds on the looping clock.
    pub time: f32,
}

impl IconFrame {
    /// A point on the 24-unit grid.
    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + Vec2::new(x, y) * self.unit()
    }

    /// Size of one grid unit in points.
    pub fn unit(&self) -> f32 {
        self.rect.width().min(self.rect.height()) / GRID
    }

    /// The standard line.
    pub fn stroke(&self) -> Stroke {
        Stroke::new(LINE * self.unit(), self.color)
    }

    /// The duotone fill under an icon's main shape, livelier on hover or when on.
    pub fn soft(&self) -> Color32 {
        let live = self.hover.max(self.active).clamp(0.0, 1.0);
        self.accent.gamma_multiply(SOFT_REST + SOFT_LIVE * live)
    }

    pub fn center(&self) -> Pos2 {
        self.at(12.0, 12.0)
    }
}

/// One icon in the catalog.
pub struct Icon {
    /// Name buttons refer to, such as `send`.
    pub id: &'static str,
    pub paint: fn(&Painter, &IconFrame),
}

fn all() -> &'static [Icon] {
    static ICONS: OnceLock<Vec<Icon>> = OnceLock::new();
    ICONS.get_or_init(catalog::all)
}

/// Draws the named icon with the shared finish. An unknown name draws nothing.
pub fn paint(painter: &Painter, id: &str, frame: &IconFrame) {
    let Some(icon) = all().iter().find(|icon| icon.id == id) else {
        tracing::debug!(icon = id, "no icon with this name");
        return;
    };
    let hover = frame.hover.clamp(0.0, 1.0);
    if hover > 0.01 {
        crate::paint::glow(
            painter,
            frame.rect.center(),
            frame.rect.width() * 0.75,
            frame.accent.gamma_multiply(HALO * hover),
        );
    }
    // `back_out` overshoots a little before settling, which reads as a spring.
    let scale = 1.0 + POP * egui::emath::easing::back_out(hover) - SINK * frame.press;
    let popped = IconFrame {
        rect: Rect::from_center_size(frame.rect.center(), frame.rect.size() * scale),
        ..*frame
    };
    (icon.paint)(painter, &popped);
}

/// Whether an icon with this id is in the catalog.
#[cfg(test)]
pub fn exists(id: &str) -> bool {
    all().iter().any(|icon| icon.id == id)
}

/** Draws an open polyline with round ends. Opaque lines also get round joints;
translucent ones keep the line's own joints so overlaps do not show darker blots. */
pub fn polyline(painter: &Painter, points: &[Pos2], stroke: Stroke) {
    if points.len() < 2 || stroke.color.a() == 0 {
        return;
    }
    painter.add(egui::Shape::line(points.to_vec(), stroke));
    let radius = stroke.width / 2.0;
    if stroke.color.a() == u8::MAX {
        for point in &points[1..points.len() - 1] {
            painter.circle_filled(*point, radius, stroke.color);
        }
    }
    let last = points.len() - 1;
    cap(
        painter,
        points[0],
        points[0] - points[1],
        radius,
        stroke.color,
    );
    cap(
        painter,
        points[last],
        points[last] - points[last - 1],
        radius,
        stroke.color,
    );
}

/// A half disc past a line's end, so the end is round without overlapping the line.
fn cap(painter: &Painter, end: Pos2, outward: Vec2, radius: f32, color: Color32) {
    if outward.length_sq() < 1e-6 {
        return;
    }
    let angle = outward.angle();
    let steps = CAP_STEPS;
    let mut outline = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        let turn =
            angle - std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * step as f32 / steps as f32;
        outline.push(end + Vec2::angled(turn) * radius);
    }
    painter.add(egui::Shape::convex_polygon(outline, color, Stroke::NONE));
}

/// Segments in a round line end.
const CAP_STEPS: usize = 8;

/** Fills a shape with the icon's duotone color. The outline must be
star-shaped around its average point, which holds for every icon outline. */
pub fn soft_fill(painter: &Painter, frame: &IconFrame, outline: &[Pos2]) {
    if outline.len() < 3 {
        return;
    }
    let sum = outline
        .iter()
        .fold(Vec2::ZERO, |total, point| total + point.to_vec2());
    let center = (sum / outline.len() as f32).to_pos2();
    let tint = frame.soft();
    let mut mesh = egui::epaint::Mesh::default();
    crate::paint::fill_polygon(
        &mut mesh,
        center,
        outline,
        1,
        crate::paint::pixel(painter),
        |_| tint,
    );
    painter.add(egui::Shape::mesh(mesh));
}

/// Fills a circle with the icon's duotone color.
pub fn soft_circle(painter: &Painter, frame: &IconFrame, center: Pos2, radius: f32) {
    painter.circle_filled(center, radius, frame.soft());
}

/// Rotates a point around a pivot.
pub fn rotate(point: Pos2, pivot: Pos2, radians: f32) -> Pos2 {
    let (sin, cos) = radians.sin_cos();
    let offset = point - pivot;
    pivot
        + Vec2::new(
            offset.x * cos - offset.y * sin,
            offset.x * sin + offset.y * cos,
        )
}

/// Points along a circular arc, angles in radians clockwise from +x.
pub fn arc(center: Pos2, radius: f32, start: f32, sweep: f32, steps: usize) -> Vec<Pos2> {
    let steps = steps.max(1);
    (0..=steps)
        .map(|step| center + Vec2::angled(start + sweep * step as f32 / steps as f32) * radius)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_ids_are_unique() {
        let mut ids: Vec<&str> = all().iter().map(|icon| icon.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert!(count > 0);
    }

    #[test]
    fn grid_maps_to_rect() {
        let frame = IconFrame {
            rect: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::splat(48.0)),
            color: Color32::BLACK,
            accent: Color32::WHITE,
            hover: 0.0,
            press: 0.0,
            active: 0.0,
            time: 0.0,
        };
        assert_eq!(frame.at(0.0, 0.0), Pos2::new(10.0, 20.0));
        assert_eq!(frame.at(24.0, 24.0), Pos2::new(58.0, 68.0));
        assert!((frame.unit() - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn rotate_quarter_turn() {
        let point = rotate(Pos2::new(1.0, 0.0), Pos2::ZERO, std::f32::consts::FRAC_PI_2);
        assert!((point.x).abs() < 1e-5 && (point.y - 1.0).abs() < 1e-5);
    }
}
