//! Paper & Ink: Tally's palette, type scale, and spacing.
//!
//! Two schemes share one shape. Light is warm paper with ink text; dark is a
//! lamp-lit charcoal, designed on its own rather than inverted. Colour is
//! reserved for selection, priority, and errors — the interface is carried by
//! whitespace, weight, and hairlines.

use gpui::{
    BoxShadow, FontWeight, Rgba, SharedString, WindowAppearance, div, hsla, point, prelude::*, px,
    rgb,
};

use crate::i18n::t;

/// The serif used for titles and the wordmark: Newsreader, bundled.
pub(crate) const SERIF: &str = "Newsreader";
/// The bundled sans used for every piece of content.
pub(crate) const SANS: &str = "Instrument Sans";
/// Monospace family for inline code.
pub(crate) const MONO: &str = "Menlo";
/// The display serif used only for the wordmark.
pub(crate) const WORDMARK: &str = "Newsreader";

/// Height of a task row, in points.
pub(crate) const ROW_HEIGHT: f32 = 44.0;
/// Height of the blended title strip, in points.
pub(crate) const TITLE_STRIP: f32 = 36.0;
/// Sidebar width, in points.
pub(crate) const SIDEBAR_WIDTH: f32 = 208.0;
/// Horizontal gutter inside the content column, in points.
pub(crate) const GUTTER: f32 = 24.0;

/// Colours used by every widget in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Theme {
    /// The window's paper.
    pub(crate) background: Rgba,
    /// The sidebar and other chrome.
    pub(crate) panel: Rgba,
    /// Cards, inputs, and raised surfaces.
    pub(crate) surface: Rgba,
    /// Hairline rules and quiet borders.
    pub(crate) border: Rgba,
    /// Primary text.
    pub(crate) text: Rgba,
    /// Secondary text and metadata.
    pub(crate) muted: Rgba,
    /// Rules, disabled marks, and the quietest text.
    pub(crate) faint: Rgba,
    /// The selection wash.
    pub(crate) selected: Rgba,
    /// Text drawn on the selection wash.
    pub(crate) selected_text: Rgba,
    /// The hover wash.
    pub(crate) hover: Rgba,
    /// The pressed wash, one step stronger than hover.
    pub(crate) pressed: Rgba,
    /// The sage accent: rules, dots, and focus, never body copy.
    pub(crate) accent: Rgba,
    /// Error text.
    pub(crate) danger: Rgba,
    /// The wash behind error text.
    pub(crate) danger_background: Rgba,
    /// Priority dots and labels.
    pub(crate) priority_1: Rgba,
    pub(crate) priority_2: Rgba,
    pub(crate) priority_3: Rgba,
    pub(crate) priority_4: Rgba,
}

impl Theme {
    /// A small ambient shadow and a fine upper highlight for raised controls.
    pub(crate) fn raised_shadow(self) -> Vec<BoxShadow> {
        let dark = self.background.r < 0.5;
        vec![
            BoxShadow {
                color: hsla(0.08, 0.24, 0.08, if dark { 0.24 } else { 0.065 }),
                offset: point(px(0.0), px(1.5)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.1, 0.35, 0.96, if dark { 0.035 } else { 0.30 }),
                offset: point(px(0.0), px(-1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
            },
        ]
    }

    /// A wider shadow and upper edge for floating menus and popovers.
    pub(crate) fn floating_shadow(self) -> Vec<BoxShadow> {
        let dark = self.background.r < 0.5;
        vec![
            BoxShadow {
                color: hsla(0.08, 0.24, 0.06, if dark { 0.34 } else { 0.11 }),
                offset: point(px(0.0), px(5.0)),
                blur_radius: px(12.0),
                spread_radius: px(-2.0),
            },
            BoxShadow {
                color: hsla(0.1, 0.35, 0.96, if dark { 0.03 } else { 0.28 }),
                offset: point(px(0.0), px(-1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
            },
        ]
    }

    /// A directional shadow that lifts the sidebar from the work area.
    pub(crate) fn sidebar_shadow(self) -> Vec<BoxShadow> {
        let dark = self.background.r < 0.5;
        vec![
            BoxShadow {
                color: hsla(0.08, 0.2, 0.06, if dark { 0.22 } else { 0.065 }),
                offset: point(px(2.0), px(0.0)),
                blur_radius: px(5.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.1, 0.35, 0.96, if dark { 0.025 } else { 0.25 }),
                offset: point(px(-1.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
            },
        ]
    }

    /// Warm paper with ink text.
    pub(crate) fn light() -> Self {
        Self {
            background: rgb(0xF1_EC_E2),
            panel: rgb(0xE9_E1_D4),
            surface: rgb(0xFC_FA_F5),
            border: rgb(0xD8_CE_BC),
            text: rgb(0x1D_1B_18),
            muted: rgb(0x6E_6A_63),
            faint: rgb(0xA3_9C_90),
            selected: rgb(0xE9_E2_D2),
            selected_text: rgb(0x26_31_1F),
            hover: rgb(0xF0_EA_DE),
            pressed: rgb(0xE7_DF_CF),
            accent: rgb(0x6F_8F_72),
            danger: rgb(0xA9_48_3A),
            danger_background: rgb(0xF4_E4_DF),
            priority_1: rgb(0xA9_48_3A),
            priority_2: rgb(0x8C_61_1F),
            priority_3: rgb(0x42_64_7F),
            priority_4: rgb(0x9A_94_8B),
        }
    }

    /// Lamp-lit charcoal, designed on its own.
    pub(crate) fn dark() -> Self {
        Self {
            background: rgb(0x17_16_14),
            panel: rgb(0x20_1E_1A),
            surface: rgb(0x29_26_21),
            border: rgb(0x3A_35_2D),
            text: rgb(0xEF_EA_E2),
            muted: rgb(0xA3_9B_8F),
            faint: rgb(0x6E_67_5C),
            selected: rgb(0x2E_2B_24),
            selected_text: rgb(0xF4_EF_E6),
            hover: rgb(0x22_1F_1B),
            pressed: rgb(0x2A_26_20),
            accent: rgb(0x9C_BB_9C),
            danger: rgb(0xE2_90_7E),
            danger_background: rgb(0x38_23_20),
            priority_1: rgb(0xE2_90_7E),
            priority_2: rgb(0xD9_AE_68),
            priority_3: rgb(0x8F_B2_CE),
            priority_4: rgb(0x6E_67_5C),
        }
    }

    /// Returns the scheme the window's appearance asks for.
    pub(crate) fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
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

/// Which scheme the person asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ThemeMode {
    /// Follow the system appearance.
    #[default]
    System,
    /// Always paper.
    Light,
    /// Always lamp.
    Dark,
}

impl ThemeMode {
    /// Resolves the requested mode against the window's current appearance.
    pub(crate) fn resolve(self, appearance: WindowAppearance) -> Theme {
        match self {
            Self::System => Theme::for_appearance(appearance),
            Self::Light => Theme::light(),
            Self::Dark => Theme::dark(),
        }
    }

    /// The menu label for this mode.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => t("Follow System"),
            Self::Light => t("Light"),
            Self::Dark => t("Dark"),
        }
    }

    /// The stored spelling. Stable: it is written to disk.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Parses a stored preference; anything else means "follow the system".
    pub(crate) fn parse(stored: &str) -> Self {
        match stored.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// A screen title: a large, bold serif that leads the visual hierarchy.
pub(crate) fn screen_title(theme: Theme, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .font_family(SERIF)
        .text_size(px(38.0))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.text)
        .child(text.into())
}

/// A project or card title: bold serif, clearly distinct from body text.
pub(crate) fn section_title(theme: Theme, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .font_family(SERIF)
        .text_size(px(25.0))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.text)
        .child(text.into())
}

/// An uppercase structural label, used sparingly.
pub(crate) fn label(theme: Theme, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted)
        .child(text.into().to_string().to_uppercase())
}

/// Secondary metadata at the body scale.
pub(crate) fn meta(theme: Theme, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .text_size(px(12.0))
        .text_color(theme.muted)
        .child(text.into())
}

/// Formats a date compactly: `30 Nov`.
pub(crate) fn short_date(date: tally_core::LocalDate) -> String {
    crate::i18n::numeric_date(date)
}

/// Parses a stored `#RRGGBB` colour.
pub(crate) fn parse_hex(value: &str) -> Option<Rgba> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

/// Formats a date the way the interface speaks it: `Monday, 1 December`.
pub(crate) fn long_date(date: tally_core::LocalDate) -> String {
    tally_platform::locale::format_date_full(date)
}

#[cfg(test)]
mod tests {
    use super::{Theme, ThemeMode};
    use gpui::{Rgba, WindowAppearance};

    fn channel(value: f32) -> f32 {
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Rgba) -> f32 {
        0.212_6f32.mul_add(
            channel(color.r),
            0.715_2f32.mul_add(channel(color.g), 0.072_2 * channel(color.b)),
        )
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (light, dark) = {
            let (x, y) = (luminance(a), luminance(b));
            if x > y { (x, y) } else { (y, x) }
        };
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn body_and_secondary_text_pass_aa_in_both_schemes() {
        for theme in [Theme::light(), Theme::dark()] {
            for surface in [theme.background, theme.panel, theme.surface] {
                assert!(
                    contrast(theme.text, surface) >= 4.5,
                    "primary text on {surface:?}"
                );
                assert!(
                    contrast(theme.muted, surface) >= 4.5,
                    "secondary text on {surface:?}"
                );
            }
            assert!(
                contrast(theme.danger, theme.danger_background) >= 4.5,
                "error text on its wash"
            );
            assert!(
                contrast(theme.selected_text, theme.selected) >= 4.5,
                "selected text on the selection wash"
            );
        }
    }

    #[test]
    fn priority_labels_are_legible_on_the_canvas() {
        for theme in [Theme::light(), Theme::dark()] {
            for priority in [theme.priority_1, theme.priority_2, theme.priority_3] {
                assert!(
                    contrast(priority, theme.background) >= 4.5,
                    "priority {priority:?} on the canvas"
                );
            }
        }
    }

    #[test]
    fn stored_modes_round_trip() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(ThemeMode::parse(mode.as_str()), mode);
        }
        assert_eq!(ThemeMode::parse("sepia"), ThemeMode::System);
        assert_eq!(ThemeMode::parse(""), ThemeMode::System);
    }

    #[test]
    fn system_mode_follows_the_window() {
        assert_eq!(
            ThemeMode::System.resolve(WindowAppearance::Dark),
            Theme::dark()
        );
        assert_eq!(
            ThemeMode::System.resolve(WindowAppearance::Light),
            Theme::light()
        );
        assert_eq!(
            ThemeMode::Light.resolve(WindowAppearance::Dark),
            Theme::light()
        );
        assert_eq!(
            ThemeMode::Dark.resolve(WindowAppearance::Light),
            Theme::dark()
        );
    }
}
