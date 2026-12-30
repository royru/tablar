//! Colors and type in light and dark mode, on top of the theme of the component library.

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme, Theme, ThemeConfig, ThemeMode};
use gpui_kit::*;

/// The colors that the theme of the component library has no name for.
pub struct Palette {
    background: u32,
    foreground: u32,
    muted: u32,
    line: u32,
    /// browser cards and text fields
    pub field: u32,
    /// the shelf and what floats above the lists
    pub card: u32,
    pub card_line: u32,
    /// between the parts of a card
    pub card_rule: u32,
    /// behind the favicons of pages that are not open
    pub tile: u32,
    pub card_tile: u32,
    /// selected pages and starred groups, as text or icon
    pub selected: u32,
    /// the same as a faint background
    pub selected_fill: u32,
    pub selected_opacity: f32,
    /// on buttons that remove something
    pub danger: u32,
    /// how dark the shade behind the selection panel is
    pub shade: f32,
}

const DARK: Palette = Palette {
    background: 0x0a0a0a,
    foreground: 0xfafafa,
    muted: 0xa1a1a1,
    line: 0x262626,
    field: 0x151515,
    card: 0x262421,
    card_line: 0x383531,
    card_rule: 0x6b665e,
    tile: 0x2b2b2b,
    card_tile: 0x3b3833,
    selected: 0xffea4c,
    selected_fill: 0xffea4c,
    selected_opacity: 0.1,
    danger: 0xf08a80,
    shade: 0.75,
};

const LIGHT: Palette = Palette {
    background: 0xf8f6f1,
    foreground: 0x1b1a18,
    muted: 0x67625a,
    line: 0xe0dcd2,
    field: 0xffffff,
    card: 0xe3ded2,
    card_line: 0xcfc9bb,
    card_rule: 0x9a9386,
    tile: 0xe6e2d9,
    card_tile: 0xd2ccbf,
    selected: 0x7d5c00,
    selected_fill: 0xffcc00,
    selected_opacity: 0.22,
    danger: 0xa8321f,
    shade: 0.3,
};

/// For headings and names. Not `FontWeight::MEDIUM`: the medium face of Helvetica Neue counts as
/// a bit more than 500, and for exactly 500 the regular face would be picked instead.
pub const MEDIUM: FontWeight = FontWeight(510.);

/// Makes our colors the ones that the component library loads when the mode changes.
pub fn init(cx: &mut App) {
    // the first change creates the theme
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.dark_theme = Rc::new(config(&theme.dark_theme, &DARK));
        theme.light_theme = Rc::new(config(&theme.light_theme, &LIGHT));
    });
    Theme::change(cx.window_appearance(), None, cx);
}

fn config(default: &ThemeConfig, palette: &Palette) -> ThemeConfig {
    let color = |hex: u32| Some(format!("#{hex:06x}").into());
    let mut config = default.clone();
    config.font_family = Some("Helvetica Neue".into());
    config.radius = Some(0);
    config.radius_lg = Some(0);
    config.colors.background = color(palette.background);
    config.colors.foreground = color(palette.foreground);
    config.colors.muted_foreground = color(palette.muted);
    config.colors.border = color(palette.line);
    config.colors.input = color(palette.line);
    config.colors.popover = color(palette.card);
    config.colors.popover_foreground = color(palette.foreground);
    config
}

/// Follows the appearance of the window, which is the one of the system.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    Theme::change(window.appearance(), None, cx);
    window
        .observe_window_appearance(|window, cx| Theme::change(window.appearance(), None, cx))
        .detach();
}

fn of(theme: &Theme) -> &'static Palette {
    if theme.is_dark() { &DARK } else { &LIGHT }
}

pub fn palette(cx: &App) -> &'static Palette {
    of(cx.theme())
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::{ActiveTheme, Theme};
    use gpui_kit::{TestAppContext, WindowAppearance, rgb};

    use super::{DARK, LIGHT, init, palette};

    #[gpui_kit::test]
    fn each_mode_loads_its_own_colors(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            for (mode, expected) in [
                (WindowAppearance::Light, &LIGHT),
                (WindowAppearance::Dark, &DARK),
                (WindowAppearance::Light, &LIGHT),
            ] {
                Theme::change(mode, None, cx);
                assert_eq!(cx.theme().background, rgb(expected.background).into());
                assert_eq!(cx.theme().foreground, rgb(expected.foreground).into());
                assert_eq!(palette(cx).card, expected.card);
                assert_eq!(cx.theme().font_family, "Helvetica Neue");
            }
        });
    }
}
