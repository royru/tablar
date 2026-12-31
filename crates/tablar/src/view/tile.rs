//! The gray square with the favicon of a page.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::Tablar;

use super::TablarView;
use super::row::Place;
use crate::theme::palette;

pub(super) const TILE_SIZE: f32 = 20.;

impl TablarView {
    pub(super) fn render_tile(
        &mut self,
        tablar: &Tablar,
        url: &str,
        place: Place,
        cx: &App,
    ) -> Div {
        let palette = palette(cx);
        let gray = match place {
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
            .bg(rgb(gray))
            .when_some(favicon, |tile, favicon| {
                tile.child(
                    img(favicon)
                        .size(px(14.))
                        .flex_none()
                        // some favicons are valid for browsers but not for gpui's decoder
                        .with_fallback(|| div().into_any_element()),
                )
            })
    }
}
