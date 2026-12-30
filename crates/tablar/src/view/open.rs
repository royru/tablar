//! The buttons that open pages. A click uses the default browser, and a menu that shows up while
//! hovering has the others.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use tablar_core::browser::ConnectedBrowser;

use super::TablarView;
use crate::theme::palette;

/// Creates a button from its id and label.
type NewButton = fn(String, SharedString, &App) -> Button;

impl TablarView {
    /// The connected browser that macOS opens web pages with.
    pub(super) fn default_browser(
        &self,
        browsers: &[ConnectedBrowser],
    ) -> Option<ConnectedBrowser> {
        let app = self.default_browser.as_deref()?;
        // the app may be called "Brave Browser" or "Firefox Developer Edition"
        browsers
            .iter()
            .find(|b| b.full_name == app)
            .or_else(|| browsers.iter().find(|b| app.starts_with(&b.full_name)))
            .cloned()
    }

    /// `browsers` are those that the pages can be opened in, at least one unless none is
    /// connected. `open` gets no browser if the usual one should be used.
    pub(super) fn open_button(
        &self,
        id: String,
        label: &'static str,
        browsers: Vec<ConnectedBrowser>,
        button: NewButton,
        open: impl Fn(&mut Self, Option<&ConnectedBrowser>, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let open = Rc::new(open);
        let connected = self.model.read(cx).tablar().browsers().len();
        let new = |id: String, label: SharedString, browser: Option<ConnectedBrowser>| {
            let open = open.clone();
            button(id, label, cx).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                open(this, browser.as_ref(), cx);
            }))
        };
        if browsers.len() < 2 {
            return match browsers.into_iter().next() {
                // the pages are already open in the others
                Some(only) if connected > 1 => {
                    new(id, format!("open in {}", only.name).into(), Some(only))
                }
                _ => new(id, label.into(), None),
            }
            .into_any_element();
        }

        let usual = self.default_browser(&browsers).or_else(|| {
            // the one used last may be the one where the pages are open
            (browsers.len() < connected).then(|| browsers[0].clone())
        });
        let view = cx.entity().downgrade();
        let menu_id = SharedString::from(format!("{id}-menu"));
        // another id closes the menu
        let card_id = SharedString::from(format!("{menu_id}-{}", self.menus_closed));
        let fill = palette(cx).card_tile;
        let line = palette(cx).card_rule;
        let height = px(28. * (browsers.len() + 1) as f32);
        let choices = {
            let (view, open) = (view.clone(), open.clone());
            move |cx: &App| {
                v_flex().children(browsers.iter().map(|browser| {
                    let (view, open, browser) = (view.clone(), open.clone(), browser.clone());
                    let id = format!("{id}-{}", browser.client);
                    button(id, browser.name.clone().into(), cx)
                        .w_full()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = view.update(cx, |this, cx| {
                                this.open_menu = None;
                                this.menus_closed += 1;
                                open(this, Some(&browser), cx);
                                cx.notify();
                            });
                        })
                }))
            }
        };
        HoverCard::new(card_id)
            .anchor(if self.menu_above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .open_delay(Duration::from_millis(150))
            .close_delay(Duration::from_millis(200))
            .appearance(false)
            .trigger(new(format!("{menu_id}-button"), label.into(), usual).dropdown_caret(true))
            .content(move |_, _, cx| choices(cx))
            .min_w(px(80.))
            .bg(rgb(fill))
            .border_1()
            .border_color(rgb(line))
            .shadow_md()
            .on_open_change(move |open, window, cx| {
                // it would cover the button if there is no space below
                let bottom = window.mouse_position().y + height;
                let above = bottom > window.viewport_size().height;
                let _ = view.update(cx, |this, cx| {
                    if *open {
                        this.open_menu = Some(menu_id.clone());
                        this.menu_above = above;
                    } else if this.open_menu.as_ref() == Some(&menu_id) {
                        this.open_menu = None;
                    }
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// The buttons next to an open menu stay visible while the pointer is in the menu.
    pub(super) fn is_menu_open(&self, button_id: &str) -> bool {
        self.open_menu
            .as_ref()
            .is_some_and(|menu| menu.strip_suffix("-menu") == Some(button_id))
    }
}
