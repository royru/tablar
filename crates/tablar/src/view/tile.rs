//! The square with the favicon of a page. It has a color while the page is open in a browser,
//! the same one everywhere, and is grey otherwise.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::Tablar;

use super::TablarView;
use super::row::Place;
use crate::theme::palette;

pub(super) const TILE_SIZE: f32 = 20.;

/// No yellow, which means "selected". They work in light and dark mode.
const TAB_COLORS: [u32; 8] = [
    0xb5614a, 0x4d7ca6, 0x8567a8, 0x3d8a83, 0xa65c7b, 0x6a74b8, 0x64804f, 0x94705a,
];

/// Every open page keeps its color until its last tab is closed.
#[derive(Default)]
pub(super) struct TabColors(HashMap<String, usize>);

impl TabColors {
    pub(super) fn update<'a>(&mut self, open: impl Iterator<Item = &'a str>) {
        let open: Vec<&str> = open.collect();
        let set: HashSet<&str> = open.iter().copied().collect();
        self.0.retain(|url, _| set.contains(url.as_str()));
        for url in open {
            if !self.0.contains_key(url) {
                self.0.insert(url.to_owned(), self.pick(url));
            }
        }
    }

    /// A random one of the colors that the fewest pages have.
    fn pick(&self, url: &str) -> usize {
        let mut pages = [0; TAB_COLORS.len()];
        for color in self.0.values() {
            pages[*color] += 1;
        }
        let fewest = pages.iter().min().copied().unwrap_or(0);
        let free: Vec<usize> = (0..pages.len()).filter(|c| pages[*c] == fewest).collect();
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        free[hasher.finish() as usize % free.len()]
    }

    pub(super) fn get(&self, url: &str) -> Option<u32> {
        self.0.get(url).map(|color| TAB_COLORS[*color])
    }
}

impl TablarView {
    pub(super) fn render_tile(
        &mut self,
        tablar: &Tablar,
        url: &str,
        place: Place,
        cx: &App,
    ) -> Div {
        let palette = palette(cx);
        let color = self.tab_colors.get(url);
        let grey = match place {
            Place::Shelf | Place::Panel => palette.card_tile,
            Place::Browser | Place::Group => palette.tile,
        };
        let favicon = tablar.favicon(url).and_then(|f| self.favicons.get(&f));
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TILE_SIZE))
            .bg(rgb(color.unwrap_or(grey)))
            .when_some(favicon, |tile, favicon| {
                tile.child(
                    img(favicon)
                        .size(px(14.))
                        .flex_none()
                        .grayscale(color.is_none())
                        .when(color.is_none(), |img| img.opacity(0.75))
                        // some favicons are valid for browsers but not for gpui's decoder
                        .with_fallback(|| div().into_any_element()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{TAB_COLORS, TabColors};

    #[test]
    fn open_pages_keep_different_colors() {
        let urls: Vec<String> = (0..TAB_COLORS.len()).map(|i| format!("page {i}")).collect();
        let mut colors = TabColors::default();
        colors.update(urls.iter().map(String::as_str));
        let first: Vec<_> = urls.iter().map(|url| colors.get(url).unwrap()).collect();
        let mut different = first.clone();
        different.sort();
        different.dedup();
        assert_eq!(different.len(), TAB_COLORS.len(), "none twice");

        // one is closed, and another one opened
        let next = urls[1..].iter().map(String::as_str).chain(["new"]);
        colors.update(next);
        assert_eq!(colors.get(&urls[0]), None);
        assert_eq!(colors.get("new"), Some(first[0]), "the free one");
        for (url, color) in urls.iter().zip(first).skip(1) {
            assert_eq!(colors.get(url), Some(color));
        }
    }
}
