/*!
    Animated vector icons. Each icon is one file under `icons/` that returns an
    `Icon` from `register()`. Icons are drawn on a 24-unit grid and react to the
    hover, press and active values their button passes in, so every icon can
    move in its own way without the buttons knowing about it.
*/

use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

mod catalog {
    include!(concat!(env!("OUT_DIR"), "/icons.rs"));
}

/// Grid every icon is drawn on.
const GRID: f32 = 24.0;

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

    /// The standard line, about 1.8 units wide.
    pub fn stroke(&self) -> Stroke {
        Stroke::new(1.8 * self.unit(), self.color)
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

/// Draws the named icon. An unknown name draws nothing.
pub fn paint(painter: &Painter, id: &str, frame: &IconFrame) {
    match all().iter().find(|icon| icon.id == id) {
        Some(icon) => (icon.paint)(painter, frame),
        None => tracing::debug!(icon = id, "no icon with this name"),
    }
}

/// Whether an icon with this id is in the catalog.
#[cfg(test)]
pub fn exists(id: &str) -> bool {
    all().iter().any(|icon| icon.id == id)
}

/// Draws an open polyline with round joints and caps.
pub fn polyline(painter: &Painter, points: &[Pos2], stroke: Stroke) {
    if points.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(points.to_vec(), stroke));
    for point in points {
        painter.circle_filled(*point, stroke.width / 2.0, stroke.color);
    }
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
