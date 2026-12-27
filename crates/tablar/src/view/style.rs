//! Colors and small pieces that several sections use.

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;
use tablar_core::{Group, search};

pub(super) const SELECTED: u32 = 0xffea4c;
pub(super) const OPEN: u32 = 0x58c15e;
/// Yellow looks brighter than the other colors, so its backgrounds are fainter.
pub(super) const SELECTED_FILL: f32 = 0.1;
/// Tell the curated groups of open tabs apart. No yellow or green, which mean something else.
pub(super) const GROUP_COLORS: [u32; 6] =
    [0xd8bd96, 0x8fb4e0, 0xe09aa8, 0xb9a2e6, 0x7cc5c0, 0xdb8f6c];
/// Shelf and selection panel are cards in a warm grey, with darker rows.
pub(super) const CARD: u32 = 0x262421;
pub(super) const CARD_BORDER: u32 = 0x383531;
pub(super) const CARD_ROW: u32 = 0x1e1c1a;

/// How much a button stands out. All of them are see-through and have no outline.
pub(super) enum Tone {
    Quiet,
    /// the main action, or the current choice
    Strong,
    /// acts on the selected pages
    Selected,
    Danger,
}

pub(super) trait Toned {
    fn toned(self, tone: Tone, cx: &App) -> Self;
}

impl Toned for Button {
    fn toned(self, tone: Tone, cx: &App) -> Self {
        let theme = cx.theme();
        let (color, text, fill) = match tone {
            Tone::Quiet => (theme.foreground, theme.foreground, 0.06),
            Tone::Strong => (theme.foreground, theme.foreground, 0.12),
            Tone::Selected => (rgb(SELECTED).into(), rgb(SELECTED).into(), SELECTED_FILL),
            Tone::Danger => (theme.danger, theme.button_danger_foreground, 0.2),
        };
        self.custom(
            ButtonCustomVariant::new(cx)
                // the kit draws this at 20%
                .color(color.opacity(fill * 5.))
                .foreground(text)
                .hover(color.opacity(fill * 1.6))
                .active(color.opacity(fill * 2.)),
        )
        .border_0()
    }
}

/// The small buttons revealed when hovering a row.
pub(super) fn action_button(id: String, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(SharedString::from(id))
        .xsmall()
        .label(label)
        .toned(Tone::Quiet, cx)
}

pub(super) fn dot(color: u32, size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(rgb(color).opacity(if color == SELECTED { 0.35 } else { 0.5 }))
}

pub(super) fn badge(text: &'static str, color: u32) -> impl IntoElement {
    let fill = if color == SELECTED {
        SELECTED_FILL
    } else {
        0.2
    };
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(color))
        .bg(rgb(color).opacity(fill))
        .child(text)
}

/// The name of a curated group in its color.
pub(super) fn group_tag(group: &Group, color: u32) -> Div {
    div()
        .min_w_0()
        .truncate()
        .px_2()
        .rounded_full()
        .text_xs()
        .text_color(rgb(color))
        .bg(rgb(color).opacity(0.12))
        .child(group_name(group))
}

pub(super) fn group_name(group: &Group) -> String {
    match group.label.as_str() {
        "" => "group without a name".to_owned(),
        label => label.to_owned(),
    }
}

pub(super) fn kbd(text: &'static str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(theme.foreground.opacity(0.2))
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}

pub(super) fn section_title(text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// The background of the search field, but opaque.
pub(super) fn field_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme.background.blend(theme.input_background())
}

/// Text with the words of the search marked.
pub(super) fn highlighted(text: String, words: &[String], cx: &App) -> StyledText {
    let theme = cx.theme();
    let style = HighlightStyle {
        color: Some(theme.foreground),
        background_color: Some(theme.foreground.opacity(0.22)),
        ..Default::default()
    };
    let matches = search::match_ranges(words, &text);
    StyledText::new(text).with_highlights(matches.into_iter().map(|range| (range, style)))
}

pub(super) fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
