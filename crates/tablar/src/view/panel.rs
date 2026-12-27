//! What floats above the lists: the selection panel and messages.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::Tablar;

use super::browser::open_choices;
use super::row::{Place, ROW_HEIGHT, Row};
use super::style::{CARD, CARD_BORDER, CARD_ROW, Tone, Toned, action_button, kbd, section_title};
use super::{Panel, TablarView};

/// How much of the window the selection panel covers at most.
pub(super) const PANEL_SPACE: f32 = 300.;

impl TablarView {
    /// The selection floats above the lists.
    pub(super) fn render_panel(
        &mut self,
        tablar: &Tablar,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.selection.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let n = self.selection.len();
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(section_title(format!("Selected ({n})"), cx))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("panel-close")
                            .ghost()
                            .xsmall()
                            .label("close")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
                    .child(kbd("esc", cx)),
            );

        let rows: Vec<AnyElement> = self
            .selection
            .clone()
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let title = tablar.title(&s.url).to_owned();
                let id = format!("sel-{}-{}", s.group_id.as_deref().unwrap_or("-"), s.url);
                let mut row = Row::new(id, Place::Panel, s.group_id.as_deref(), &s.url, title);
                row.border = i + 1 < n;
                self.render_row(tablar, row, cx)
            })
            .collect();
        let list = div()
            .id("selection-list")
            .max_h(px(5. * ROW_HEIGHT + 2.))
            .overflow_y_scroll()
            .track_scroll(&self.selection_scroll)
            .rounded_md()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD_ROW))
            .child(v_flex().children(rows));

        let controls = match self.panel {
            Panel::List => {
                let many = self.selected_urls().len() > 1;
                h_flex()
                    .gap_2p5()
                    .flex_wrap()
                    .child(
                        Button::new("panel-group")
                            .small()
                            .toned(Tone::Strong, cx)
                            .icon(IconName::Plus)
                            .label("group")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_new_group(window, cx)),
                            ),
                    )
                    .children(
                        open_choices(tablar, self.selected_urls().len())
                            .into_iter()
                            .map(|(browser, label)| {
                                Button::new(SharedString::from(format!("panel-{label}")))
                                    .small()
                                    .toned(Tone::Quiet, cx)
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_selected(browser.as_ref(), cx)
                                    }))
                            }),
                    )
                    .child(
                        Button::new("panel-copy")
                            .small()
                            .toned(Tone::Quiet, cx)
                            .icon(IconName::Copy)
                            .label(if many { "copy URLs" } else { "copy URL" })
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selected(cx))),
                    )
                    .when(self.selection.iter().any(|s| s.group_id.is_some()), |h| {
                        h.child(
                            Button::new("panel-remove")
                                .small()
                                .toned(Tone::Danger, cx)
                                .label(if many { "remove all" } else { "remove" })
                                .on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx))),
                        )
                    })
                    .into_any_element()
            }
            Panel::NewGroup => {
                let tag = |text: &'static str| {
                    div()
                        .flex_none()
                        .w(px(44.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.muted_foreground)
                        .child(text)
                };
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(tag("new"))
                            .child(div().flex_1().child(Input::new(&self.label_input)))
                            .child(
                                Button::new("panel-create")
                                    .toned(Tone::Strong, cx)
                                    .label("create")
                                    .on_click(cx.listener(|this, _, _, cx| this.create_group(cx))),
                            )
                            .child(
                                Button::new("panel-cancel")
                                    .ghost()
                                    .label("cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.panel = Panel::List;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex().gap_2().items_center().child(tag("add")).child(
                            div().text_color(theme.muted_foreground).child(
                                "use the \"add selected\" button to append to existing groups",
                            ),
                        ),
                    )
                    .into_any_element()
            }
        };

        let card = v_flex()
            .id("selection-panel")
            // swallow clicks so they don't reach the rows underneath
            .on_click(|_, _, cx| cx.stop_propagation())
            .occlude()
            .w_full()
            .max_w(px(900.))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD))
            .shadow_2xl()
            .child(header)
            .child(list)
            .child(controls);

        // a shade between the lists and the panel makes it stand out
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pt_10()
                .px(relative(0.08))
                .pb_5()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(black().opacity(0.), 0.),
                    linear_color_stop(black().opacity(0.75), 0.35),
                ))
                .children(self.render_toast(cx))
                .child(card)
                .into_any_element(),
        )
    }

    pub(super) fn render_toast(&self, cx: &Context<Self>) -> Option<Div> {
        let message = self.message.as_ref()?;
        let theme = cx.theme();
        let (text, border) = if message.is_error {
            (theme.button_danger_foreground, theme.danger.opacity(0.5))
        } else {
            (theme.foreground, rgb(CARD_BORDER).into())
        };
        let can_undo = message.change.is_some()
            && message.change == self.model.read(cx).tablar().last_change();
        Some(
            h_flex()
                .occlude()
                .gap_3()
                .items_center()
                .max_w(px(500.))
                .px_4()
                .py_2p5()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .shadow_lg()
                .bg(rgb(CARD))
                .text_color(text)
                .child(div().min_w_0().child(message.text.clone()))
                .when(can_undo, |toast| {
                    toast.child(
                        action_button("undo".into(), "undo", cx)
                            .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                    )
                }),
        )
    }
}
