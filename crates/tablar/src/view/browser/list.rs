//! The tabs of the open window, in a list below the cards.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;
use tablar_core::browser::{OpenTab, OpenWindow};
use tablar_core::{Group, Tablar};

use super::{WindowKey, card_border, window_key};
use crate::view::TablarView;
use crate::view::row::{Place, Row, tab_row_id};
use crate::view::selection::Selected;
use crate::view::style::{Tone, Toned, action_button, field_background, group_tag};

/// A button for all tabs of the window.
fn window_button(id: String, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(SharedString::from(id))
        .small()
        .label(label)
        .toned(Tone::Quiet, cx)
}

impl TablarView {
    /// The tabs of the open window, sorted by group.
    pub(super) fn render_list(
        &mut self,
        tablar: &Tablar,
        w: &OpenWindow,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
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
        let shelve_all =
            (!grouped).then(|| self.shelve_all_button(tablar, key, &w.tabs, cx).small());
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
        let others = tablar.browsers().into_iter().filter(|b| b.client != client);
        let moves = others.map(|browser| {
            let tabs = w.tabs.clone();
            window_button(
                format!("move-window-{client}-{window_id}-{}", browser.client),
                format!("move window to {}", browser.name),
                cx,
            )
            .on_click(
                cx.listener(move |this, _, _, cx| this.move_tabs(tabs.clone(), None, &browser, cx)),
            )
        });
        let buttons = h_flex()
            .flex_wrap()
            .gap_2p5()
            .pt_2p5()
            .child(
                window_button(
                    format!("close-window-{client}-{window_id}"),
                    "close window",
                    cx,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.close_tabs(close_all.clone(), cx)),
                ),
            )
            .child(
                window_button(
                    format!("select-window-{client}-{window_id}"),
                    "select all",
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select(select_all.clone(), cx))),
            )
            .children(shelve_all)
            .children(moves);

        v_flex()
            .debug_selector(|| "window-tabs".into())
            .p_2p5()
            .rounded_b(theme.radius)
            .border_1()
            .border_color(card_border(true, cx))
            .bg(field_background(cx))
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
                    group_tag(group, self.group_color(group)).into_any_element(),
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
        let others = tablar.browsers().into_iter().filter(|b| b.client != client);
        let moves = others.map(|browser| {
            let (tabs, label) = (tabs.clone(), label.clone());
            action_button(
                format!("move-group-{client}-{window_id}-{}-{id}", browser.client),
                format!("move to {}", browser.name),
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.move_tabs(tabs.clone(), label.clone(), &browser, cx)
            }))
        });
        h_flex()
            .h(px(28.))
            .px(px(5.))
            .gap_2()
            .items_center()
            .child(h_flex().flex_1().min_w_0().child(title))
            .children(moves)
            .child(last_button)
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
            .map(|group| group_tag(group, self.group_color(group)).into_any_element())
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
