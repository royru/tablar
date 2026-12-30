//! The buttons that open pages or move tabs to another browser. A click uses the most likely
//! browser, and a menu that shows up while hovering has all of them.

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

/// What a button does.
pub(super) enum Label {
    /// Like "open tab". The browser is only named if there is no choice.
    Open(&'static str),
    /// "move to Firefox": always with the browser, because the tabs are closed in this one.
    Move(&'static str),
}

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

    /// The one of some browsers that is most likely meant: the default one, or else the one
    /// used last.
    pub(super) fn likely_browser(
        &self,
        browsers: &[ConnectedBrowser],
        cx: &App,
    ) -> Option<ConnectedBrowser> {
        self.default_browser(browsers)
            .or_else(|| {
                // the window used last is the first
                let windows = self.model.read(cx).tablar().open_windows();
                let mut used = windows.into_iter().map(|window| window.browser);
                used.find(|used| browsers.iter().any(|b| b.client == used.client))
            })
            .or_else(|| browsers.first().cloned())
    }

    /// `browsers` are those to choose from, at least one unless none is connected. `run` gets
    /// no browser if the usual one should be used.
    pub(super) fn browser_button(
        &self,
        id: String,
        label: Label,
        browsers: Vec<ConnectedBrowser>,
        button: NewButton,
        run: impl Fn(&mut Self, Option<&ConnectedBrowser>, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let run = Rc::new(run);
        let connected = self.model.read(cx).tablar().browsers().len();
        let new = |id: String, label: SharedString, browser: Option<ConnectedBrowser>| {
            let run = run.clone();
            button(id, label, cx).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                run(this, browser.as_ref(), cx);
            }))
        };
        // if it can be any browser, the server knows best which one was used last
        let usual = if browsers.len() < connected {
            self.likely_browser(&browsers, cx)
        } else {
            self.default_browser(&browsers)
        };
        let label = match (label, &usual) {
            // the pages are already open in the others
            (Label::Open(_), Some(only)) if browsers.len() == 1 && connected > 1 => {
                format!("open in {}", only.name)
            }
            (Label::Move(to), Some(browser)) => format!("{to} {}", browser.name),
            (Label::Open(text) | Label::Move(text), _) => text.to_owned(),
        };
        if browsers.len() < 2 {
            return new(id, label.into(), usual).into_any_element();
        }

        let view = cx.entity().downgrade();
        let menu_id = SharedString::from(format!("{id}-menu"));
        // another id closes the menu
        let card_id = SharedString::from(format!("{menu_id}-{}", self.menus_closed));
        let fill = palette(cx).card_tile;
        let line = palette(cx).card_rule;
        let height = px(28. * (browsers.len() + 1) as f32);
        let choices = {
            let (view, run) = (view.clone(), run.clone());
            move |cx: &App| {
                v_flex().children(browsers.iter().map(|browser| {
                    let (view, run, browser) = (view.clone(), run.clone(), browser.clone());
                    let id = format!("{id}-{}", browser.client);
                    button(id, browser.name.clone().into(), cx)
                        .w_full()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = view.update(cx, |this, cx| {
                                this.open_menu = None;
                                this.menus_closed += 1;
                                run(this, Some(&browser), cx);
                                cx.notify();
                            });
                        })
                }))
            }
        };
        let width = self.menu_width.clone();
        let trigger = div()
            .relative()
            .child(new(format!("{menu_id}-button"), label.into(), usual).dropdown_caret(true))
            .child(
                canvas(
                    move |bounds, window, _| {
                        if bounds.contains(&window.mouse_position()) {
                            width.set(bounds.size.width);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        HoverCard::new(card_id)
            .anchor(if self.menu_above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .open_delay(Duration::from_millis(150))
            .close_delay(Duration::from_millis(200))
            .appearance(false)
            .trigger(trigger)
            .content(move |_, _, cx| choices(cx))
            // moving straight down from anywhere on the button reaches it
            .min_w(self.menu_width.get())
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
