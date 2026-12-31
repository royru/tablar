//! The tabs of the open window, in a list below the cards.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;
use tablar_core::browser::{ConnectedBrowser, OpenTab, OpenWindow};
use tablar_core::server::ClientId;
use tablar_core::{Group, Tablar};

use super::{WindowKey, card_border, window_key};
use crate::theme::{MEDIUM, palette};
use crate::view::TablarView;
use crate::view::browser_button::Label;
use crate::view::row::{Place, Row, tab_row_id};
use crate::view::selection::Selected;
use crate::view::style::{
    action_button, bar_button, button_bar, group_label, group_name, group_tag,
};

/// Where the tabs of a browser can be moved.
fn other_browsers(tablar: &Tablar, client: ClientId) -> Vec<ConnectedBrowser> {
    let mut browsers = tablar.browsers();
    browsers.retain(|b| b.client != client);
    browsers
}

impl TablarView {
    /// The tabs of the open window, sorted by group.
    pub(super) fn render_list(
        &mut self,
        tablar: &Tablar,
        w: &OpenWindow,
        cx: &Context<Self>,
    ) -> Div {
        let key = window_key(w);
        let (client, window_id) = key;
        let sections = tablar.sections(w.tabs.clone());
        let grouped = sections.iter().any(|(group, _)| group.is_some());
        let sections: Vec<AnyElement> = sections
            .into_iter()
            .map(|(group, tabs)| {
                let rows: Vec<AnyElement> = tabs
                    .iter()
                    .map(|tab| self.render_tab(tablar, tab, group, cx))
                    .collect();
                let header =
                    grouped.then(|| self.render_section_header(tablar, key, group, tabs, cx));
                v_flex().children(header).children(rows).into_any_element()
            })
            .collect();

        // with groups, it is next to "not in a group"
        let shelve_all = (!grouped).then(|| {
            self.shelve_all_button(tablar, key, &w.tabs, cx)
                .small()
                .px_2p5()
        });
        let close_all = w.tabs.clone();
        let select_all: Vec<Selected> = w
            .tabs
            .iter()
            // a new group gets the order of the browser
            .rev()
            .map(|t| Selected {
                group_id: None,
                url: t.url.clone(),
            })
            .collect();
        let others = other_browsers(tablar, client);
        let tabs = w.tabs.clone();
        let move_window = (!others.is_empty()).then(|| {
            self.browser_button(
                format!("move-window-{client}-{window_id}"),
                Label::Move("move window to"),
                others,
                bar_button,
                move |this, to, cx| this.move_tabs(tabs.clone(), None, to, cx),
                cx,
            )
        });
        let buttons = button_bar()
            .pt_2p5()
            .child(
                bar_button(
                    format!("select-window-{client}-{window_id}"),
                    "select all",
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select(select_all.clone(), cx))),
            )
            .children(shelve_all)
            .children(move_window)
            .child(
                bar_button(
                    format!("close-window-{client}-{window_id}"),
                    "close window",
                    cx,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.close_tabs(close_all.clone(), cx)),
                ),
            );

        v_flex()
            .debug_selector(|| "window-tabs".into())
            .p_2p5()
            .border_1()
            .border_color(card_border(true, cx))
            .bg(rgb(palette(cx).field))
            .child(v_flex().gap_3().children(sections))
            .child(buttons)
    }

    /// Shelves the tabs of a window that are neither in a group nor on the shelf.
    fn shelve_all_button(
        &self,
        tablar: &Tablar,
        (client, window_id): WindowKey,
        tabs: &[OpenTab],
        cx: &Context<Self>,
    ) -> Button {
        let mut urls: Vec<String> = Vec::new();
        for tab in tabs {
            if !tablar.is_shelved(&tab.url) && !urls.contains(&tab.url) {
                urls.push(tab.url.clone());
            }
        }
        let done = urls.is_empty();
        action_button(
            format!("shelve-all-{client}-{window_id}"),
            if done { "on shelf" } else { "shelve all" },
            cx,
        )
        .disabled(done)
        .on_click(cx.listener(move |this, _, _, cx| this.shelve_all(urls.clone(), cx)))
    }

    /// The line above the tabs of a group in the list.
    fn render_section_header(
        &mut self,
        tablar: &Tablar,
        (client, window_id): WindowKey,
        group: Option<&Group>,
        tabs: Vec<OpenTab>,
        cx: &Context<Self>,
    ) -> Div {
        let (title, last_button) = match group {
            Some(group) => {
                let close = tabs.clone();
                (
                    self.group_colors
                        .get(&group.id)
                        .map_or(div().truncate(), group_label)
                        .font_weight(MEDIUM)
                        .child(group_name(group))
                        .into_any_element(),
                    // the pages stay in the group
                    action_button(
                        format!("close-group-{client}-{window_id}-{}", group.id),
                        "close group",
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.close_tabs(close.clone(), cx)),
                    ),
                )
            }
            None => (
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("not in a group")
                    .into_any_element(),
                self.shelve_all_button(tablar, (client, window_id), &tabs, cx),
            ),
        };
        let id = group.map_or("", |group| &group.id);
        let label = group.map(|group| group.label.clone());
        let others = other_browsers(tablar, client);
        let move_tabs = (!others.is_empty()).then(|| {
            self.browser_button(
                format!("move-group-{client}-{window_id}-{id}"),
                Label::Move("move to"),
                others,
                action_button,
                move |this, to, cx| this.move_tabs(tabs.clone(), label.clone(), to, cx),
                cx,
            )
        });
        h_flex()
            .h(px(30.))
            .border_b_1()
            .border_color(cx.theme().foreground.opacity(0.25))
            .gap_2()
            .items_center()
            .child(h_flex().flex_1().min_w_0().child(title))
            .child(
                button_bar()
                    .flex_none()
                    .children(move_tabs)
                    .child(last_button),
            )
    }

    /// A tab in the list. `section` is the group that it is shown under.
    fn render_tab(
        &mut self,
        tablar: &Tablar,
        tab: &OpenTab,
        section: Option<&Group>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let close = tab.clone();
        let title = if tab.title.is_empty() {
            tab.url.clone()
        } else {
            tab.title.clone()
        };
        let id = tab_row_id(tab);
        let mut row = Row::new(id.clone(), Place::Browser, None, &tab.url, title);
        row.tags = tablar
            .groups_of(std::slice::from_ref(tab))
            .into_iter()
            .filter(|group| section.is_none_or(|s| s.id != group.id))
            .map(|group| group_tag(group, cx).into_any_element())
            .collect();
        let target = tab.clone();
        row.actions.push(
            action_button(format!("{id}-jump"), "jump", cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_tab(&target, cx);
                }))
                .into_any_element(),
        );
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
            action_button(format!("{id}-close"), "close", cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tabs(vec![close.clone()], cx);
                }))
                .into_any_element(),
        );
        self.render_row(tablar, row, cx)
    }
}
