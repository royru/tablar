//! The card of a browser window: its title, and an icon for each tab.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::{OpenTab, OpenWindow};
use tablar_core::timefmt::ago_label;
use tablar_core::{Group, Tablar};

use super::{CARD_GAP, WindowKey, card_border, listed_windows, window_key};
use crate::view::TablarView;
use crate::view::style::{GROUP_COLORS, field_background, group_name, group_tag, plural};

/// How long the icon of a tab takes to appear or disappear.
const FADE: Duration = Duration::from_millis(350);

/// A tab that was closed while its window stays open.
pub(in crate::view) struct ClosedTab {
    window: WindowKey,
    /// where it was on the card
    ix: usize,
    tab: OpenTab,
}

/// How many icons fit on a small card, next to its padding and border.
fn icons_on(card_width: f32) -> usize {
    (((card_width - 22.) / 25.) as usize).max(2)
}

/// Which of `n` tabs get an icon: all if there is `room`, or else as many as fit next to
/// "+12", and always the active one.
fn shown_icons(n: usize, active: usize, room: usize) -> Range<usize> {
    if n <= room {
        return 0..n;
    }
    let start = (active + 1).saturating_sub(room - 1);
    start..start + room - 1
}

impl TablarView {
    /// The card of a window. A click shows its tabs in a list below the cards.
    pub(super) fn render_card(
        &mut self,
        tablar: &Tablar,
        w: &OpenWindow,
        outlined: bool,
        width: f32,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let key = window_key(w);
        let (client, window_id) = key;
        let open = self.open_window == Some(key);
        let n = w.tabs.len();
        let mut details = format!("{} · {n} tab{}", w.browser.name, plural(n));
        if let Some(t) = w.last_focused {
            details += &format!(" · {}", ago_label(t, now));
        }
        // in this order, so that the first ones get different colors
        let groups = tablar.groups_of(&w.tabs);
        for group in &groups {
            self.group_color(group);
        }
        let header = v_flex()
            .id(SharedString::from(format!("window-{client}-{window_id}")))
            .debug_selector(|| format!("window-{client}-{window_id}"))
            .px_2p5()
            .py_1p5()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_window(key, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(w.title.clone()),
                    )
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .xsmall()
                        .text_color(theme.muted_foreground),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(details),
            )
            .child(
                self.render_icons(tablar, w, icons_on(width), cx)
                    .pt_2()
                    .pb_2p5(),
            )
            // the list has the names
            .child(self.render_groups(if open { &[] } else { &groups }));
        v_flex()
            .flex_none()
            .w(px(width))
            .rounded_t(theme.radius)
            .border_1()
            .border_color(card_border(outlined, cx))
            .bg(field_background(cx))
            .map(|card| {
                if open {
                    // over the gap and the border of the list
                    card.border_b_0().pb(px(CARD_GAP + 2.))
                } else {
                    card.rounded_b(theme.radius)
                }
            })
            .child(header)
            .into_any_element()
    }

    /// Keeps the tabs that were closed since the last change for a moment, to fade them out.
    pub(in crate::view) fn note_closed_tabs(&mut self, cx: &mut Context<Self>) {
        let windows = listed_windows(self.model.read(cx).tablar());
        let tabs: HashMap<_, _> = windows
            .into_iter()
            .map(|w| (window_key(&w), w.tabs))
            .collect();
        let before = std::mem::replace(&mut self.known_tabs, tabs);
        let mut closed = Vec::new();
        for (window, old) in before {
            let Some(new) = self.known_tabs.get(&window) else {
                continue;
            };
            for (ix, tab) in old.into_iter().enumerate() {
                if new.iter().all(|t| t.tab_id != tab.tab_id) {
                    closed.push(tab.tab_id);
                    self.closed_tabs.push(ClosedTab { window, ix, tab });
                }
            }
        }
        if closed.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FADE).await;
            let _ = this.update(cx, |this, cx| {
                this.closed_tabs.retain(|c| !closed.contains(&c.tab.tab_id));
                cx.notify();
            });
        })
        .detach();
    }

    /// Every group keeps its color until Tablar quits.
    pub(super) fn group_color(&mut self, group: &Group) -> u32 {
        let next = self.group_colors.len();
        let color = *self.group_colors.entry(group.id.clone()).or_insert(next);
        GROUP_COLORS[color % GROUP_COLORS.len()]
    }

    /// The name of the group that the tabs of a window belong to, or a dot for each if there
    /// are several.
    fn render_groups(&mut self, groups: &[&Group]) -> Div {
        // also there without groups, so that all cards have the same height
        let line = h_flex().h(px(24.)).pb_1().items_center().gap_1p5();
        match groups {
            [group] => line.child(group_tag(group, self.group_color(group))),
            groups => line.children(groups.iter().map(|group| {
                let name = SharedString::from(group_name(group));
                div()
                    .id(SharedString::from(format!("group-dot-{}", group.id)))
                    .size(px(9.))
                    .rounded_full()
                    .bg(rgb(self.group_color(group)).opacity(0.85))
                    .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            })),
        }
    }

    /// The favicons of a window's tabs. Clicking one shows the tab in its browser.
    fn render_icons(
        &mut self,
        tablar: &Tablar,
        w: &OpenWindow,
        room: usize,
        cx: &Context<Self>,
    ) -> Div {
        let active = w.tabs.iter().position(|t| t.active).unwrap_or(0);
        let shown = shown_icons(w.tabs.len(), active, room);
        let hidden = w.tabs.len() - shown.len();
        let mut icons: Vec<AnyElement> = Vec::new();
        for tab in &w.tabs[shown.clone()] {
            let icon = self.render_icon(tablar, tab, cx);
            icons.push(
                icon.with_animation(
                    SharedString::from(format!("fade-in-{}-{}", tab.client, tab.tab_id)),
                    Animation::new(FADE).with_easing(ease_in_out),
                    |icon, delta| icon.opacity(delta),
                )
                .into_any_element(),
            );
        }
        if hidden == 0 {
            let key = window_key(w);
            let closed: Vec<_> = self
                .closed_tabs
                .iter()
                .filter(|c| c.window == key)
                .collect();
            let closed: Vec<_> = closed.into_iter().map(|c| (c.ix, c.tab.clone())).collect();
            for (ix, tab) in closed.into_iter().take(room - icons.len()) {
                let icon = self.render_icon(tablar, &tab, cx).with_animation(
                    SharedString::from(format!("fade-out-{}-{}", tab.client, tab.tab_id)),
                    Animation::new(FADE).with_easing(ease_in_out),
                    |icon, delta| icon.opacity(1. - delta),
                );
                icons.insert(ix.min(icons.len()), icon.into_any_element());
            }
        }
        h_flex()
            .gap(px(3.))
            .children(icons)
            .when(hidden > 0, |icons| {
                icons.child(
                    div()
                        .pl(px(6.))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("+{hidden}")),
                )
            })
    }

    fn render_icon(&mut self, tablar: &Tablar, tab: &OpenTab, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let favicon = self.render_favicon(tablar, &tab.url, cx);
        let title = SharedString::from(if tab.title.is_empty() {
            tab.url.clone()
        } else {
            tab.title.clone()
        });
        let color = tablar
            .groups_of(std::slice::from_ref(tab))
            .first()
            .map(|group| self.group_color(group));
        let target = tab.clone();
        div()
            .id(SharedString::from(format!(
                "icon-{}-{}",
                tab.client, tab.tab_id
            )))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(22.))
            .rounded(px(5.))
            .border_1()
            .border_color(if tab.active {
                theme.foreground.opacity(0.7)
            } else {
                transparent_black()
            })
            .hover(|icon| icon.bg(theme.foreground.opacity(0.15)))
            .child(
                div()
                    .when(!tab.active, |icon| icon.opacity(0.7))
                    .child(favicon),
            )
            .when_some(color, |icon, color| {
                icon.child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .right(px(3.))
                        .bottom(px(-5.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(rgb(color).opacity(0.8)),
                )
            })
            .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                // the rest of the card expands it
                cx.stop_propagation();
                this.show_tab(&target, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::card_width;
    use super::{icons_on, shown_icons};

    #[test]
    fn the_active_tab_always_has_an_icon() {
        assert_eq!(shown_icons(3, 0, 8), 0..3);
        assert_eq!(shown_icons(8, 7, 8), 0..8);
        assert_eq!(shown_icons(20, 0, 8), 0..7);
        assert_eq!(shown_icons(20, 6, 8), 0..7);
        assert_eq!(shown_icons(20, 7, 8), 1..8);
        assert_eq!(shown_icons(20, 19, 8), 13..20);
    }

    #[test]
    fn icons_fit_on_the_cards() {
        assert_eq!(icons_on(card_width(760.)), 10);
        assert_eq!(icons_on(card_width(480.)), 6, "the smallest window");
    }
}
