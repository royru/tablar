//! The browser section: open windows and their tabs.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;
use tablar_core::Tablar;
use tablar_core::browser::OpenWindow;
use tablar_core::timefmt::time_label;

use super::TablarView;
use super::row::{Place, Row, tab_row_id};
use super::selection::Selected;
use super::style::{OPEN, Tone, Toned, action_button, dot, field_background, plural};

impl TablarView {
    pub(super) fn render_browser(
        &mut self,
        tablar: &Tablar,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let windows = tablar.open_windows();
        let header = self.section_header(
            "BROWSER",
            (!windows.is_empty()).then_some((
                "browser-toggle",
                self.browser_expanded,
                "browser management",
            )),
            |this| this.browser_expanded = !this.browser_expanded,
            cx,
        );

        let body = if !tablar.is_connected() {
            div()
                .text_color(theme.muted_foreground)
                .child("Start a browser with the Tablar extension turned on.")
                .into_any_element()
        } else if windows.is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .child("No open windows.")
                .into_any_element()
        } else if !self.browser_expanded {
            h_flex()
                .id("browser-summary")
                .gap_2p5()
                .overflow_hidden()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browser_expanded = true;
                    cx.notify();
                }))
                .children(windows.iter().map(|w| {
                    let n = w.tabs.len();
                    let when = w
                        .last_focused
                        .map(|t| format!(" - {}", time_label(t, now)))
                        .unwrap_or_default();
                    v_flex()
                        .flex_none()
                        .max_w(px(300.))
                        .px_2p5()
                        .py_1p5()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.input)
                        .bg(field_background(cx))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .child(w.title.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .text_color(theme.muted_foreground)
                                .child(dot(OPEN, 10.))
                                .child(
                                    div()
                                        .truncate()
                                        .child(format!("{n} tab{}{when}", plural(n))),
                                ),
                        )
                }))
                .into_any_element()
        } else {
            let mut list = v_flex().gap_3();
            for (ix, w) in windows.into_iter().enumerate() {
                list = list.child(self.render_window(tablar, ix, w, cx));
            }
            list.into_any_element()
        };

        v_flex()
            .gap_4()
            .px_5()
            .pt_6()
            .pb_5()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_window(
        &mut self,
        tablar: &Tablar,
        ix: usize,
        w: OpenWindow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let rows: Vec<AnyElement> = w
            .tabs
            .iter()
            .map(|tab| {
                let close = tab.clone();
                let title = if tab.title.is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                };
                let id = tab_row_id(ix, tab);
                let mut row = Row::new(id.clone(), Place::Browser, None, &tab.url, title);
                let shelved = tablar.is_shelved(&tab.url);
                let url = tab.url.clone();
                row.actions.push(
                    action_button(
                        format!("{id}-shelve"),
                        if shelved { "on shelf" } else { "shelve" },
                        cx,
                    )
                    .disabled(shelved)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.shelve(url.clone(), cx);
                    }))
                    .into_any_element(),
                );
                row.actions.push(
                    action_button(format!("{id}-close"), "close tab", cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tabs(vec![close.clone()], cx);
                        }))
                        .into_any_element(),
                );
                self.render_row(tablar, row, cx)
            })
            .collect();

        let close_all = w.tabs.clone();
        let select_all: Vec<Selected> = w
            .tabs
            .iter()
            .map(|t| Selected {
                group_id: None,
                url: t.url.clone(),
            })
            .collect();
        let buttons = h_flex()
            .gap_2p5()
            .pt_2p5()
            .child(
                Button::new(SharedString::from(format!("close-window-{ix}")))
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label("close window")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.close_tabs(close_all.clone(), cx)),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("select-window-{ix}")))
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label("select all")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select(select_all.clone(), cx)),
                    ),
            );

        let header = h_flex()
            .gap_2()
            .items_center()
            .px(px(5.))
            .pt_1()
            .pb_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .child(w.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child(w.browser_name.clone()),
            );

        v_flex()
            .p_2p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .bg(field_background(cx))
            .child(header)
            .children(rows)
            .child(buttons)
            .into_any_element()
    }
}
