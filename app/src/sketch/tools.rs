/*!
    What the user can draw with. A new shape is one entry in `TOOLS` naming a
    shape from `dendri_agent::drawing::shapes`; its button follows from the list.
*/

use dendri_agent::drawing::shapes::{self, Shape};
use dendri_core::Rgba;

/// What a tool does with a pull of the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Draws this shape.
    Draw(&'static str),
    /// Draws a wide see-through line over words, like a highlighter.
    Mark,
    /// Picks drawings, to delete them together.
    Erase,
}

/// One button of the drawing tools.
#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    /// What settings call it.
    pub id: &'static str,
    /// Its name on hover.
    pub name: &'static str,
    pub icon: &'static str,
    pub act: Act,
}

impl Tool {
    /// The shape it draws; nothing for the eraser.
    pub fn shape(&self) -> Option<&'static Shape> {
        match self.act {
            Act::Draw(shape) => shapes::find(shape),
            Act::Mark => shapes::find(FREEHAND),
            Act::Erase => None,
        }
    }
}

/// The shape that follows the pointer.
const FREEHAND: &str = "curve";

/// Every tool, left to right. The first is the one to start with.
pub const TOOLS: &[Tool] = &[
    Tool {
        id: "pen",
        name: "Pen",
        icon: "pen",
        act: Act::Draw(FREEHAND),
    },
    Tool {
        id: "marker",
        name: "Marker",
        icon: "marker",
        act: Act::Mark,
    },
    Tool {
        id: "line",
        name: "Line",
        icon: "line",
        act: Act::Draw("line"),
    },
    Tool {
        id: "arrow",
        name: "Arrow",
        icon: "arrow",
        act: Act::Draw("arrow"),
    },
    Tool {
        id: "box",
        name: "Box",
        icon: "square",
        act: Act::Draw("rounded_box"),
    },
    Tool {
        id: "circle",
        name: "Circle",
        icon: "circle",
        act: Act::Draw("circle"),
    },
    Tool {
        id: "triangle",
        name: "Triangle",
        icon: "triangle",
        act: Act::Draw("triangle"),
    },
    Tool {
        id: "check",
        name: "Check mark",
        icon: "tick",
        act: Act::Draw("check"),
    },
    Tool {
        id: "cross",
        name: "Cross",
        icon: "close",
        act: Act::Draw("cross"),
    },
    Tool {
        id: "eraser",
        name: "Eraser: click a drawing or drag over several, then delete them",
        icon: "eraser",
        act: Act::Erase,
    },
];

/// The tool called `id`, or the first when there is none.
pub fn tool(id: &str) -> &'static Tool {
    TOOLS.iter().find(|tool| tool.id == id).unwrap_or(&TOOLS[0])
}

/// Colors to draw in, by name. The first is the one to start with.
pub const COLORS: &[(&str, Rgba)] = &[
    ("Red", Rgba::new(229, 56, 59, 255)),
    ("Yellow", Rgba::new(255, 196, 0, 255)),
    ("Green", Rgba::new(22, 163, 98, 255)),
    ("Blue", Rgba::new(37, 99, 235, 255)),
    ("White", Rgba::new(255, 255, 255, 255)),
    ("Black", Rgba::new(17, 24, 39, 255)),
];

/// The color called `name`, or the first when there is none.
pub fn ink(name: &str) -> Rgba {
    COLORS
        .iter()
        .find(|(known, _)| *known == name)
        .unwrap_or(&COLORS[0])
        .1
}

/// Line thicknesses in points, which one button goes through in turn.
pub const WIDTHS: &[f32] = &[3.0, 5.0, 9.0];
/// How much wider than a line the marker is, and how much of its color covers what is under it.
pub const MARKER_WIDER: f32 = 5.0;
pub const MARKER_STRENGTH: f32 = 0.42;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_draws_a_shape_there_is_and_has_an_icon() {
        for tool in TOOLS {
            assert_eq!(
                tool.shape().is_none(),
                tool.act == Act::Erase,
                "{}",
                tool.id
            );
            assert!(crate::icon::exists(tool.icon), "{}", tool.icon);
        }
    }

    #[test]
    fn an_unknown_name_in_settings_means_the_first() {
        assert_eq!(tool("circle").id, "circle");
        assert_eq!(tool("airbrush"), &TOOLS[0]);
        assert_eq!(ink("Blue"), COLORS[3].1);
        assert_eq!(ink(""), COLORS[0].1);
    }
}
