//! Small pieces that several sections use. The colors are in [`crate::theme`].

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;
use tablar_core::{Group, search};

use crate::theme::{MEDIUM, palette};

/// The margin on both sides of the page, in pixels.
pub(super) const PAGE_MARGIN: f32 = 20.;
/// The column with the dates, left of the pages.
const DATE_WIDTH: f32 = 52.;

/// How much a button stands out. All of them are see-through and have no outline.
pub(super) enum Tone {
    Quiet,
    /// the main action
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
        let palette = palette(cx);
        let foreground = cx.theme().foreground;
        let (color, text, fill) = match tone {
            Tone::Quiet => (foreground, foreground, 0.07),
            Tone::Strong => (foreground, foreground, 0.18),
            Tone::Selected => (
                rgb(palette.selected_fill).into(),
                rgb(palette.selected).into(),
                palette.selected_opacity,
            ),
            Tone::Danger => (foreground, rgb(palette.danger).into(), 0.07),
        };
        self.custom(
            ButtonCustomVariant::new(cx)
                // the kit draws this at 20%
                .color(color.opacity(fill * 5.))
                .foreground(text)
                .hover(color.opacity(fill * 1.8))
                .active(color.opacity(fill * 2.4)),
        )
        .border_0()
    }
}

/// Buttons that belong together touch, with a hairline between them.
pub(super) fn button_bar() -> Div {
    h_flex().flex_wrap().gap(px(1.))
}

/// The buttons of a window, a group or the selection.
pub(super) fn bar_button(id: String, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(SharedString::from(id))
        .small()
        .px_2p5()
        .label(label)
        .toned(Tone::Quiet, cx)
}

/// The smaller buttons in a row.
pub(super) fn action_button(id: String, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(SharedString::from(id))
        .xsmall()
        .px_2()
        .label(label)
        .toned(Tone::Quiet, cx)
}

/// The name of a curated group next to a page.
pub(super) fn group_tag(group: &Group, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .min_w_0()
        .truncate()
        .px_1p5()
        .text_xs()
        .text_color(theme.muted_foreground)
        .bg(theme.foreground.opacity(0.07))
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
        .border_1()
        .border_color(theme.foreground.opacity(0.2))
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}

/// The largest text, for what a section is about.
pub(super) fn heading() -> Div {
    div()
        .text_size(px(26.))
        .line_height(px(32.))
        .font_weight(MEDIUM)
}

/// A date on the left and its pages on the right.
pub(super) fn dated(date: impl IntoElement, pages: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .items_start()
        .child(
            div()
                .flex_none()
                .w(px(DATE_WIDTH))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(date),
        )
        .child(div().flex_1().min_w_0().child(pages))
}

/// The title of an open group.
pub(super) fn group_label(color: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .px_2()
        .py_0p5()
        .bg(color)
        .text_color(white())
}

/// Text with the words of the search marked.
pub(super) fn highlighted(text: String, words: &[String], cx: &App) -> StyledText {
    highlighted_in(cx.theme().foreground, text, words)
}

/// The same for the words in another color.
pub(super) fn highlighted_in(color: Hsla, text: String, words: &[String]) -> StyledText {
    let style = HighlightStyle {
        color: Some(color),
        background_color: Some(color.opacity(0.22)),
        ..Default::default()
    };
    let matches = search::match_ranges(words, &text);
    StyledText::new(text).with_highlights(matches.into_iter().map(|range| (range, style)))
}

pub(super) fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
