//! The shelf section: pages captured on their own.

use gpui_kit::component::{ActiveTheme, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::timefmt::time_label;
use tablar_core::{Group, Tablar};

use super::TablarView;
use super::row::{Place, Row, shelf_row_id};
use super::style::{PAGE_MARGIN, Tone, Toned, action_button, bar_button, dated, heading};
use crate::theme::palette;

/// Cuts a row in half, which shows that there is more to scroll to.
pub(super) const SHELF_HEIGHT: f32 = 196.;

impl TablarView {
    pub(super) fn render_shelf(
        &mut self,
        tablar: &Tablar,
        shelf: &[&Group],
        searching: bool,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = palette(cx);
        let header = h_flex()
            .px(px(PAGE_MARGIN))
            .justify_between()
            .items_center()
            .child(heading().child("Shelf"))
            .child(
                bar_button(
                    "shelf-toggle".into(),
                    if self.shelf_expanded {
                        "minimize"
                    } else {
                        "expand"
                    },
                    cx,
                )
                .icon(Icon::new(if self.shelf_expanded {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shelf_expanded = !this.shelf_expanded;
                    cx.notify();
                })),
            );

        // the padding scrolls with the pages, so a long shelf is cut off by the card
        let mut body = v_flex().gap_3().px(px(PAGE_MARGIN)).pb_5();
        if shelf.is_empty() {
            let text = if searching {
                "No shelved pages match."
            } else {
                "No pages on the shelf. Shelve open tabs above, or pages with a right-click in the browser."
            };
            body = body.child(div().text_color(cx.theme().muted_foreground).child(text));
        }
        let mut sections: Vec<(String, Vec<AnyElement>)> = Vec::new();
        for group in shelf {
            // ranked search results have no meaningful time order
            let label = if searching {
                String::new()
            } else {
                time_label(group.ts_modified, now)
            };
            if sections.last().is_none_or(|(last, _)| *last != label) {
                sections.push((label, Vec::new()));
            }
            for url in &group.pages {
                let gid = group.id.clone();
                let page = url.clone();
                let mut row = Row::new(
                    shelf_row_id(&group.id, url),
                    Place::Shelf,
                    Some(&group.id),
                    url,
                    tablar.title(url).to_owned(),
                );
                row.actions.push(
                    action_button(format!("{}-remove", row.id), "remove", cx)
                        .toned(Tone::Danger, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_pages(vec![(gid.clone(), page.clone())], cx);
                        }))
                        .into_any_element(),
                );
                let row = self.render_row(tablar, row, cx);
                if let Some((_, rows)) = sections.last_mut() {
                    rows.push(row);
                }
            }
        }
        for (label, rows) in sections {
            body = body.child(
                dated(div().pt(px(7.)).child(label), v_flex().children(rows), cx)
                    .border_t_1()
                    .border_color(rgb(palette.card_rule)),
            );
        }

        let list = div()
            .id("shelf-list")
            .when(!self.shelf_expanded, |d| {
                d.max_h(px(SHELF_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&self.shelf_scroll.handle)
                    .on_scroll(self.shelf_scroll.listener())
            })
            .child(body);

        // a band from edge to edge
        v_flex()
            .gap_3()
            .mt_6()
            .mx(px(-PAGE_MARGIN))
            .pt_4()
            .bg(rgb(palette.card))
            .overflow_hidden()
            .child(header)
            .child(list)
            .into_any_element()
    }
}
