//! The shelf section: pages captured on their own.

use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::timefmt::time_label;
use tablar_core::{Group, Tablar};

use super::TablarView;
use super::row::{Place, Row, shelf_row_id};
use super::style::{CARD, CARD_BORDER, CARD_ROW, Tone, Toned, action_button};

/// Cuts a row in half, which shows that there is more to scroll to.
pub(super) const SHELF_HEIGHT: f32 = 190.;

impl TablarView {
    pub(super) fn render_shelf(
        &mut self,
        tablar: &Tablar,
        shelf: &[&Group],
        searching: bool,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let header = self.section_header(
            "SHELF",
            Some(("shelf-toggle", self.shelf_expanded, "shelf")),
            |this| this.shelf_expanded = !this.shelf_expanded,
            cx,
        );

        // the padding scrolls with the pages, so a long shelf is cut off by the card
        let mut body = v_flex().gap_1p5().pb_4();
        if shelf.is_empty() {
            body = body.child(div().text_color(theme.muted_foreground).child(if searching {
                "No shelved pages match."
            } else {
                "No pages on the shelf. Shelve open tabs above, or pages with a right-click in the browser."
            }));
        }
        let mut last_label = String::new();
        for group in shelf {
            // ranked search results have no meaningful time order
            if !searching {
                let label = time_label(group.ts_modified, now);
                if label != last_label {
                    body = body.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(label.clone()),
                    );
                    last_label = label;
                }
            }
            let n = group.pages.len();
            let mut rows = Vec::with_capacity(n);
            for (i, url) in group.pages.iter().enumerate() {
                let gid = group.id.clone();
                let page = url.clone();
                let mut row = Row::new(
                    shelf_row_id(&group.id, url),
                    Place::Shelf,
                    Some(&group.id),
                    url,
                    tablar.title(url).to_owned(),
                );
                row.border = i + 1 < n;
                row.actions.push(
                    action_button(format!("{}-remove", row.id), "remove", cx)
                        .toned(Tone::Danger, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_pages(vec![(gid.clone(), page.clone())], cx);
                        }))
                        .into_any_element(),
                );
                rows.push(self.render_row(tablar, row, cx));
            }
            body = body.child(
                v_flex()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(CARD_BORDER))
                    .bg(rgb(CARD_ROW))
                    .overflow_hidden()
                    .children(rows),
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

        v_flex()
            .gap_3()
            .mt_6()
            .px_4()
            .pt_4()
            .rounded_xl()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD))
            .overflow_hidden()
            .child(header)
            .child(list)
            .into_any_element()
    }
}
