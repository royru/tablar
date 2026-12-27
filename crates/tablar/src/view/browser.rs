//! The browser section: a row with a card for each open window, and a list with the tabs of one.

mod card;
mod list;

use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::Tablar;
use tablar_core::browser::{ConnectedBrowser, OpenWindow};
use tablar_core::server::ClientId;

pub(super) use self::card::ClosedTab;
use super::TablarView;
use super::style::plural;

/// Window ids are only unique within their browser.
pub(super) type WindowKey = (ClientId, i64);

pub(super) fn window_key(window: &OpenWindow) -> WindowKey {
    (window.browser.client, window.window_id)
}

/// The windows with their tabs from right to left: new ones open on the right, so the first
/// ones are most likely those that the user is working with.
pub(super) fn listed_windows(tablar: &Tablar) -> Vec<OpenWindow> {
    let mut windows = tablar.open_windows();
    for window in &mut windows {
        window.tabs.reverse();
    }
    windows
}

/// Where `n` pages can be opened, with the labels of the buttons. Only if there are several
/// browsers does the user have to choose one.
pub(super) fn open_choices(tablar: &Tablar, n: usize) -> Vec<(Option<ConnectedBrowser>, String)> {
    let browsers = tablar.browsers();
    if browsers.len() < 2 {
        return vec![(None, format!("open tab{}", plural(n)))];
    }
    browsers
        .into_iter()
        .map(|b| {
            let label = format!("open in {}", b.name);
            (Some(b), label)
        })
        .collect()
}

/// How many small cards are visible at a time. The half one shows that there are more.
const VISIBLE_CARDS: f32 = 2.5;
/// Between the cards, in pixels.
const CARD_GAP: f32 = 10.;
/// The margin on both sides of the page, in pixels.
const PAGE_MARGIN: f32 = 20.;
/// How long the row takes to scroll to a card.
const SLIDE: Duration = Duration::from_millis(200);

/// The row of cards goes on to the right edge of the window.
fn card_width(window_width: f32) -> f32 {
    (window_width - PAGE_MARGIN - 2. * CARD_GAP) / VISIBLE_CARDS
}

/// The left and right edge of a card in the window, if the row is scrolled by `offset`.
fn card_edges(ix: usize, window_width: f32, offset: f32) -> (f32, f32) {
    let width = card_width(window_width);
    let left = PAGE_MARGIN + ix as f32 * (width + CARD_GAP) + offset;
    (left, left + width)
}

fn card_border(outlined: bool, cx: &App) -> Hsla {
    if outlined {
        cx.theme().foreground.opacity(0.35)
    } else {
        cx.theme().input
    }
}

impl TablarView {
    /// Shows the tabs of the window used last, or hides those that are shown.
    pub(super) fn toggle_windows(&mut self, cx: &mut Context<Self>) {
        let windows = self.model.read(cx).tablar().open_windows();
        let mut keys = windows.iter().map(window_key);
        let shown = keys.clone().find(|key| self.open_window == Some(*key));
        if let Some(key) = shown.or(keys.next()) {
            self.toggle_window(key, cx);
        }
    }

    /// Shows the tabs of a window instead of those of another one, or hides them.
    fn toggle_window(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        if self.open_window == Some(key) {
            self.open_window = None;
        } else {
            self.open_window = Some(key);
            self.scroll_to_card(key, cx);
        }
        cx.notify();
    }

    /// Slides the row until the whole card is visible.
    fn scroll_to_card(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let windows = self.model.read(cx).tablar().open_windows();
        let Some(ix) = windows.iter().position(|w| window_key(w) == key) else {
            return;
        };
        let handle = self.card_scroll.clone();
        let row: f32 = handle.bounds().size.width.into();
        let from = handle.offset().x;
        let (left, right) = card_edges(ix, row, from.into());
        let distance = if left < PAGE_MARGIN {
            PAGE_MARGIN - left
        } else {
            (row - PAGE_MARGIN - right).min(0.)
        };
        let to = (from + px(distance)).clamp(-handle.max_offset().x, px(0.));
        if to == from {
            return;
        }
        self._card_slide = cx.spawn(async move |this, cx| {
            let start = Instant::now();
            loop {
                let done = (start.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.);
                let x = from + (to - from) * ease_in_out(done);
                handle.set_offset(point(x, px(0.)));
                if this.update(cx, |_, cx| cx.notify()).is_err() || done == 1. {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
        });
    }

    pub(super) fn render_browser(
        &mut self,
        tablar: &Tablar,
        window_width: Pixels,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let width = card_width(window_width.into());
        let windows = listed_windows(tablar);
        let hint = if !tablar.is_connected() {
            Some("Start a browser with the Tablar extension turned on.")
        } else if windows.is_empty() {
            Some("No open windows.")
        } else {
            None
        };
        // like the active tab of a browser, the card of the open window goes over into its list
        let open = windows
            .iter()
            .position(|w| self.open_window == Some(window_key(w)));
        let list = open.map(|ix| {
            let offset = self.card_scroll.offset().x.into();
            let (left, right) = card_edges(ix, window_width.into(), offset);
            let radius: f32 = theme.radius.into();
            let end = f32::from(window_width) - PAGE_MARGIN;
            self.render_list(tablar, &windows[ix], cx)
                // no round corner where the card continues the side of the list
                .when(left >= PAGE_MARGIN + radius, |list| {
                    list.rounded_tl(theme.radius)
                })
                .when(right <= end - radius, |list| list.rounded_tr(theme.radius))
        });
        let cards: Vec<AnyElement> = windows
            .iter()
            .enumerate()
            .map(|(ix, w)| {
                let outlined = ix == open.unwrap_or(0);
                self.render_card(tablar, w, outlined, width, now, cx)
            })
            .collect();
        let row = (!cards.is_empty()).then(|| {
            h_flex()
                .id("windows")
                .mx(px(-PAGE_MARGIN))
                .px(px(PAGE_MARGIN))
                .gap(px(CARD_GAP))
                .items_start()
                .overflow_x_scroll()
                .track_scroll(&self.card_scroll)
                // the page scrolls up and down
                .restrict_scroll_to_axis()
                // the open card covers the upper border of the list
                .when(open.is_some(), |row| row.mb(px(-1.)))
                .children(cards)
        });

        // reversed, to paint the cards above the list
        div()
            .flex()
            .flex_col_reverse()
            .pb_5()
            .children(list)
            .children(row)
            .children(hint.map(|text| div().text_color(theme.muted_foreground).child(text)))
            .into_any_element()
    }
}
