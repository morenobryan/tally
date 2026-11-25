//! The task list's palette.
//!
//! A dark, low-chrome scheme: the list itself is the interface, so colour is
//! reserved for selection, priority, and errors.

use gpui::{Rgba, rgb};

/// Colours used by every widget in the window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) background: Rgba,
    pub(crate) panel: Rgba,
    pub(crate) border: Rgba,
    pub(crate) text: Rgba,
    pub(crate) muted: Rgba,
    pub(crate) selected: Rgba,
    pub(crate) hover: Rgba,
    pub(crate) accent: Rgba,
    pub(crate) danger: Rgba,
    pub(crate) danger_background: Rgba,
    pub(crate) priority_1: Rgba,
    pub(crate) priority_2: Rgba,
    pub(crate) priority_3: Rgba,
    pub(crate) priority_4: Rgba,
}

impl Theme {
    pub(crate) fn dark() -> Self {
        Self {
            background: rgb(0x1b_1c_1e),
            panel: rgb(0x23_25_29),
            border: rgb(0x34_37_3c),
            text: rgb(0xe8_e9_ea),
            muted: rgb(0x8b_90_98),
            selected: rgb(0x2f_4a_6b),
            hover: rgb(0x29_2c_31),
            accent: rgb(0x74_a7_e0),
            danger: rgb(0xf0_a0_a0),
            danger_background: rgb(0x3a_23_25),
            priority_1: rgb(0xe0_6c_75),
            priority_2: rgb(0xd8_a6_57),
            priority_3: rgb(0x7a_a2_d6),
            priority_4: rgb(0x6b_70_78),
        }
    }

    /// Returns the dot colour for a priority label (`P1` through `P4`).
    pub(crate) fn priority(self, label: &str) -> Rgba {
        match label {
            "P1" => self.priority_1,
            "P2" => self.priority_2,
            "P3" => self.priority_3,
            _ => self.priority_4,
        }
    }
}
