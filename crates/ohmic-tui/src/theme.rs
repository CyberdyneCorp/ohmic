//! Colours for dark and light terminals.

use termite::Color;
use termite::immediate::CellStyle;

use crate::wave::state::COLORS;

/// The two looks of the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Light text on a dark ground.
    #[default]
    Dark,
    /// Dark text on a light ground.
    Light,
}

impl Appearance {
    /// Reads the `COLORFGBG` variable that some terminals set to their
    /// foreground and background palette entries, such as `0;15`.
    pub(crate) fn from_terminal(value: Option<&str>) -> Self {
        let background = value.and_then(|value| value.rsplit(';').next());
        match background {
            Some("7" | "15") => Self::Light,
            _ => Self::Dark,
        }
    }

    /// The other look.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// The colours of one look, by role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Theme {
    /// Behind plots and text.
    pub(crate) surface: Color,
    /// Behind bars, lists and overlays.
    pub(crate) panel: Color,
    /// Behind the selected row.
    pub(crate) selected: Color,
    /// Main text.
    pub(crate) text: Color,
    /// Secondary text.
    pub(crate) muted: Color,
    /// Frames and axis lines.
    pub(crate) line: Color,
    /// Grid lines.
    pub(crate) grid: Color,
    /// Keys, focus and the active tab.
    pub(crate) accent: Color,
    /// Text on `accent`.
    pub(crate) on_accent: Color,
    /// Cursor lines.
    pub(crate) cursor: Color,
    /// Behind a trace where a cursor crosses it, and behind a marked range.
    pub(crate) mark: Color,
    /// Success.
    pub(crate) good: Color,
    /// Warnings.
    pub(crate) warning: Color,
    /// Errors.
    pub(crate) error: Color,
    /// Traces. The order keeps neighbours apart for colour-blind readers.
    traces: [Color; COLORS],
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Theme = Theme {
    surface: rgb(0x19_1919),
    panel: rgb(0x24_2424),
    selected: rgb(0x3a_3a3a),
    text: rgb(0xef_efef),
    muted: rgb(0x9c_9c9c),
    line: rgb(0x5a_5a5a),
    grid: rgb(0x38_3838),
    accent: rgb(0x6a_abf1),
    on_accent: rgb(0x19_1919),
    cursor: rgb(0xd0_d0d0),
    mark: rgb(0x33_3d4a),
    good: rgb(0x0a_ac23),
    warning: rgb(0xfb_b315),
    error: rgb(0xf0_6a6b),
    traces: [
        rgb(0x33_8ced),
        rgb(0xe7_6624),
        rgb(0x00_a888),
        rgb(0xd2_8e05),
        rgb(0xe2_4d8b),
        rgb(0x0a_ac23),
        rgb(0x98_87ef),
        rgb(0xeb_6263),
    ],
};

const LIGHT: Theme = Theme {
    surface: rgb(0xff_ffff),
    panel: rgb(0xf0_f0f0),
    selected: rgb(0xd8_dee6),
    text: rgb(0x19_1919),
    muted: rgb(0x60_6060),
    line: rgb(0x9a_9a9a),
    grid: rgb(0xdc_dcdc),
    accent: rgb(0x1b_64be),
    on_accent: rgb(0xff_ffff),
    cursor: rgb(0x40_4040),
    mark: rgb(0xcc_e3fd),
    good: rgb(0x00_7a14),
    warning: rgb(0x8a_5a00),
    error: rgb(0xc0_2829),
    traces: [
        rgb(0x25_7de0),
        rgb(0xf4_7230),
        rgb(0x00_b894),
        rgb(0xf2_a600),
        rgb(0xee_7fac),
        rgb(0x00_8a17),
        rgb(0x6a_4ce2),
        rgb(0xec_4647),
    ],
};

impl Theme {
    /// The colours of a look.
    pub(crate) const fn of(appearance: Appearance) -> &'static Self {
        match appearance {
            Appearance::Dark => &DARK,
            Appearance::Light => &LIGHT,
        }
    }

    /// The colour of trace number `index`.
    pub(crate) const fn trace(&self, index: usize) -> Color {
        self.traces[index % COLORS]
    }

    /// Main text on the surface.
    pub(crate) const fn base(&self) -> CellStyle {
        CellStyle::new().fg(self.text).bg(self.surface)
    }

    /// Main text on a panel.
    pub(crate) const fn on_panel(&self) -> CellStyle {
        CellStyle::new().fg(self.text).bg(self.panel)
    }

    /// Secondary text.
    pub(crate) const fn faint(&self) -> CellStyle {
        CellStyle::new().fg(self.muted)
    }

    /// The name of a key.
    pub(crate) const fn key(&self) -> CellStyle {
        CellStyle::new().fg(self.accent).bold()
    }

    /// An active item.
    pub(crate) const fn active(&self) -> CellStyle {
        CellStyle::new().fg(self.on_accent).bg(self.accent).bold()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_background_picks_the_look() {
        assert_eq!(Appearance::from_terminal(Some("0;15")), Appearance::Light);
        assert_eq!(Appearance::from_terminal(Some("0;default;7")), Appearance::Light);
        assert_eq!(Appearance::from_terminal(Some("15;0")), Appearance::Dark);
        assert_eq!(Appearance::from_terminal(None), Appearance::Dark);
    }

    /// Relative luminance as WCAG 2 defines it.
    fn luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else { panic!("not rgb") };
        let part = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_looks() {
        for theme in [&DARK, &LIGHT] {
            for ground in [theme.surface, theme.panel] {
                for ink in [theme.text, theme.muted, theme.accent, theme.warning, theme.error] {
                    assert!(contrast(ink, ground) >= 4.5, "{ink:?} on {ground:?}");
                }
            }
            assert!(contrast(theme.on_accent, theme.accent) >= 4.5);
            assert!(contrast(theme.text, theme.selected) >= 4.5);
        }
    }
}
