//! The card of a browser window: its title, and an icon for each tab.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::Tablar;
use tablar_core::browser::{OpenTab, OpenWindow};
use tablar_core::timefmt::ago_label;

use super::{CARD_GAP, WindowKey, card_border, listed_windows, window_key};
use crate::theme::{MEDIUM, palette};
use crate::view::TablarView;
use crate::view::row::Place;
use crate::view::tile::TILE_SIZE;

/// How long the icon of a tab takes to appear or disappear.
const FADE: Duration = Duration::from_millis(350);

/// A tab that was closed while its window stays open.
pub(in crate::view) struct ClosedTab {
    window: WindowKey,
    /// where it was on the card
    ix: usize,
    tab: OpenTab,
}

/// Around the tiles of a group, and between them.
const BOX_PADDING: f32 = 4.;
/// A tile with its part of the box around it.
const BOX_SIZE: f32 = TILE_SIZE + 2. * BOX_PADDING;
const BOX_GAP: f32 = 6.;
/// The room for "+12".
const MORE_WIDTH: f32 = 28.;

/// How wide the boxes with some tabs are. `groups` has a number for the group of each tab.
fn boxes_width(groups: &[usize]) -> f32 {
    let boxes = groups.chunk_by(|a, b| a == b).count() as f32;
    let tiles = groups.len() as f32 * (TILE_SIZE + BOX_PADDING);
    tiles + boxes * (BOX_PADDING + BOX_GAP) - BOX_GAP
}

/// Which tabs get an icon: all if they fit, or else as many as fit next to "+12", and always
/// the active one.
fn shown_icons(groups: &[usize], active: usize, width: f32) -> Range<usize> {
    if boxes_width(groups) <= width {
        return 0..groups.len();
    }
    let fits =
        |range: &Range<usize>| boxes_width(&groups[range.clone()]) + BOX_GAP + MORE_WIDTH <= width;
    let mut shown = 0..active + 1;
    while shown.len() > 1 && !fits(&shown) {
        shown.start += 1;
    }
    while shown.end < groups.len() && fits(&(shown.start..shown.end + 1)) {
        shown.end += 1;
    }
    shown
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
        let mut details = w.browser.name.clone();
        // on the cards of a narrow window, the title needs the room
        if let Some(t) = w.last_focused.filter(|_| width >= 220.) {
            details += &format!(" · {}", ago_label(t, now));
        }
        let header = v_flex()
            .id(SharedString::from(format!("window-{client}-{window_id}")))
            .debug_selector(|| format!("window-{client}-{window_id}"))
            .px_2p5()
            .pt_1p5()
            .pb_2p5()
            .gap_1p5()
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
                            .font_weight(MEDIUM)
                            .child(w.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.55))
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(details),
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
            // next to the padding and the border
            .child(self.render_icons(tablar, w, width - 22., cx));
        v_flex()
            .flex_none()
            .w(px(width))
            .border_1()
            .border_color(card_border(outlined, cx))
            .bg(rgb(palette(cx).field))
            // over the gap and the border of the list
            .when(open, |card| card.border_b_0().pb(px(CARD_GAP + 2.)))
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
                this.color_groups(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The tabs of a window with those that were just closed, where they were.
    pub(in crate::view) fn with_closed_tabs(&self, w: &OpenWindow) -> Vec<OpenTab> {
        let mut tabs = w.tabs.clone();
        let key = window_key(w);
        for closed in self.closed_tabs.iter().filter(|c| c.window == key) {
            tabs.insert(closed.ix.min(tabs.len()), closed.tab.clone());
        }
        tabs
    }

    /// The favicons of a window's tabs, with a box around those of each group. Clicking one
    /// shows the tab in its browser.
    fn render_icons(
        &mut self,
        tablar: &Tablar,
        w: &OpenWindow,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        // in the same order as in the list
        let sections = tablar.sections(self.with_closed_tabs(w));
        let mut tabs = Vec::new();
        let mut groups = Vec::new();
        let mut colors = Vec::new();
        for (ix, (group, section)) in sections.into_iter().enumerate() {
            colors.push(group.and_then(|group| self.group_colors.get(&group.id)));
            groups.extend(section.iter().map(|_| ix));
            tabs.extend(section);
        }
        let is_open = |tab: &OpenTab| w.tabs.iter().any(|t| t.tab_id == tab.tab_id);
        let active = tabs.iter().position(|t| t.active && is_open(t));
        let shown = shown_icons(&groups, active.unwrap_or(0), width);
        let hidden = tabs.iter().filter(|tab| is_open(tab)).count()
            - tabs[shown.clone()].iter().filter(|t| is_open(t)).count();

        let mut boxes: Vec<Div> = Vec::new();
        let mut start = shown.start;
        for chunk in groups[shown].chunk_by(|a, b| a == b) {
            let color = colors[chunk[0]];
            let icons = tabs[start..start + chunk.len()].iter().enumerate();
            let icons = icons.map(|(ix, tab)| {
                let open = is_open(tab);
                let fade = if open { "in" } else { "out" };
                self.render_icon(tablar, tab, open, cx)
                    // they share the space between them
                    .when(ix > 0, |icon| icon.ml(px(-BOX_PADDING)))
                    .with_animation(
                        SharedString::from(format!("fade-{fade}-{}-{}", tab.client, tab.tab_id)),
                        Animation::new(FADE).with_easing(ease_in_out),
                        move |icon, delta| icon.opacity(if open { delta } else { 1. - delta }),
                    )
            });
            boxes.push(
                h_flex()
                    .flex_none()
                    .children(icons.collect::<Vec<_>>())
                    .map(|row| match color {
                        Some(color) => row.bg(color),
                        // without a box, the tiles start where the title does
                        None if boxes.is_empty() => row.ml(px(-BOX_PADDING)),
                        None => row,
                    }),
            );
            start += chunk.len();
        }
        h_flex()
            .h(px(BOX_SIZE))
            .gap(px(BOX_GAP))
            .children(boxes)
            .when(hidden > 0, |icons| {
                icons.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("+{hidden}")),
                )
            })
    }

    fn render_icon(
        &mut self,
        tablar: &Tablar,
        tab: &OpenTab,
        open: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = SharedString::from(if tab.title.is_empty() {
            tab.url.clone()
        } else {
            tab.title.clone()
        });
        let foreground = cx.theme().foreground;
        let target = tab.clone();
        div()
            .id(SharedString::from(format!(
                "icon-{}-{}",
                tab.client, tab.tab_id
            )))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(BOX_SIZE))
            .when(tab.active && open, |icon| icon.bg(foreground))
            .child(
                self.render_tile(tablar, &tab.url, Place::Browser, cx)
                    .hover(|tile| tile.opacity(0.8)),
            )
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
    use super::{boxes_width, shown_icons};

    #[test]
    fn the_active_tab_always_has_an_icon() {
        let width = boxes_width(&[0; 8]);
        assert_eq!(shown_icons(&[0; 3], 0, width), 0..3);
        assert_eq!(shown_icons(&[0; 8], 7, width), 0..8);
        assert_eq!(shown_icons(&[0; 20], 0, width), 0..6);
        assert_eq!(shown_icons(&[0; 20], 5, width), 0..6);
        assert_eq!(shown_icons(&[0; 20], 6, width), 1..7);
        assert_eq!(shown_icons(&[0; 20], 19, width), 14..20);
        assert_eq!(shown_icons(&[0; 20], 19, 0.), 19..20);
    }

    #[test]
    fn boxes_need_more_room() {
        let width = boxes_width(&[0; 8]);
        assert_eq!(shown_icons(&[0, 0, 1, 1, 2, 2, 3, 3], 0, width), 0..5);
        assert_eq!(shown_icons(&[0, 0, 1, 1, 2, 2, 3, 3], 7, width), 3..8);
    }

    #[test]
    fn icons_fit_on_the_cards() {
        let icons = |window| shown_icons(&[0; 30], 0, card_width(window) - 22.).len();
        assert_eq!(icons(760.), 9);
        assert_eq!(icons(480.), 4, "the smallest window");
    }
}
