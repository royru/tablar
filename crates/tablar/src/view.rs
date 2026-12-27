//! The Tablar window. Holds UI-only state (selection, filter, what is
//! expanded, which title is being edited) and renders from [`AppModel`].
//! All data changes go through [`AppModel::apply`].
//!
//! From top to bottom: browser, search, shelf and history, with the selection panel floating
//! above them. They share the selection and the cursor, so they are one view, whose methods are
//! spread over the modules below.

mod browser;
mod commands;
mod history;
mod panel;
mod row;
mod scroll;
mod selection;
mod shelf;
mod style;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Copy, Input, InputEvent, InputState, Redo, Undo};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::OpenTab;
use tablar_core::model::now_ms;
use tablar_core::search;

use self::browser::{ClosedTab, WindowKey};
use self::commands::Message;
use self::panel::PANEL_SPACE;
use self::scroll::NestedScroll;
use self::selection::{Selected, visible_groups};
use self::style::section_title;
use crate::favicons::FaviconCache;
use crate::menu::{Minimize, Zoom};
use crate::model::{AppModel, ModelEvent};
use crate::{
    CloseWindow, CursorDown, CursorUp, Escape, ExtendDown, ExtendUp, FocusSearch, GoToResults,
    GroupSelection, OpenGroup, OpenPage, SortByModification, SortByUsage, StarredOnly,
    ToggleBrowser, TogglePage, ToggleShelf,
};

/// How many pages of a group show before "+ n more".
const ROW_LIMIT: usize = 4;
/// How many groups the history shows at first, and adds with "show more".
const HISTORY_PAGE: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Modified,
    Used,
    Starred,
}

#[derive(PartialEq, Eq)]
enum Panel {
    List,
    NewGroup,
}

pub struct TablarView {
    model: Entity<AppModel>,
    focus: FocusHandle,
    search: Entity<InputState>,
    label_input: Entity<InputState>,
    title_input: Entity<InputState>,
    query: String,
    /// the words of `query`
    words: Vec<String>,
    filter: Filter,
    selection: Vec<Selected>,
    panel: Panel,
    message: Option<Message>,
    /// the browser window whose tabs are shown
    open_window: Option<WindowKey>,
    card_scroll: ScrollHandle,
    /// the tabs of each window at the last change
    known_tabs: HashMap<WindowKey, Vec<OpenTab>>,
    /// index into `GROUP_COLORS`, for the groups that had open tabs
    group_colors: HashMap<String, usize>,
    /// just closed: their icons are still fading out
    closed_tabs: Vec<ClosedTab>,
    shelf_expanded: bool,
    expanded_groups: HashSet<String>,
    history_limit: usize,
    editing_group: Option<String>,
    favicons: FaviconCache,
    shelf_scroll: NestedScroll,
    selection_scroll: ScrollHandle,
    page_scroll: ScrollHandle,
    /// The row last clicked or reached with the keyboard.
    cursor: Option<String>,
    /// Only the keyboard shows the cursor.
    cursor_visible: bool,
    /// Scroll to the cursor in the next frame.
    reveal: Rc<Cell<bool>>,
    _debounce: Task<()>,
    _message_timer: Task<()>,
    _clock: Task<()>,
    _card_slide: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl TablarView {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let label_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Describe the new group. What were you doing?")
        });
        let title_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("describe this group"));

        let subscriptions = vec![
            cx.observe(&model, |this, _, cx| {
                this.note_closed_tabs(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &model,
                window,
                |this, model, event, window, cx| match event {
                    ModelEvent::SelectPages => {
                        let urls = model.update(cx, |m, _| m.take_pending_selection());
                        this.select_urls(urls, cx);
                        window.activate_window();
                        cx.activate(true);
                    }
                    ModelEvent::Error(e) => {
                        this.show_message(format!("Something went wrong: {e}"), true, cx)
                    }
                },
            ),
            cx.subscribe_in(
                &search,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        // wait until the user stops typing
                        this._debounce = cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(200))
                                .await;
                            let _ = this.update(cx, |this, cx| this.set_query(value, cx));
                        });
                    }
                    InputEvent::PressEnter { .. } => this.go_to_results(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &label_input,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.create_group(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &title_input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit_title(cx),
                    _ => {}
                },
            ),
        ];

        let mut view = TablarView {
            model: model.clone(),
            focus: cx.focus_handle(),
            search,
            label_input,
            title_input,
            query: String::new(),
            words: Vec::new(),
            filter: Filter::Modified,
            selection: Vec::new(),
            panel: Panel::List,
            message: None,
            open_window: None,
            card_scroll: ScrollHandle::new(),
            known_tabs: HashMap::new(),
            group_colors: HashMap::new(),
            closed_tabs: Vec::new(),
            shelf_expanded: false,
            expanded_groups: HashSet::new(),
            history_limit: HISTORY_PAGE,
            editing_group: None,
            favicons: FaviconCache::default(),
            shelf_scroll: NestedScroll::default(),
            selection_scroll: ScrollHandle::new(),
            page_scroll: ScrollHandle::new(),
            cursor: None,
            cursor_visible: false,
            reveal: Rc::default(),
            _debounce: Task::ready(()),
            _message_timer: Task::ready(()),
            // the cards say how many minutes ago their window was used
            _clock: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(60))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
            _card_slide: Task::ready(()),
            _subscriptions: subscriptions,
        };
        // the window may have been opened because the extension asked to curate pages
        let pending = model.update(cx, |m, _| m.take_pending_selection());
        view.select_urls(pending, cx);
        view
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.history_limit = HISTORY_PAGE;
        cx.notify();
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.words = search::tokenize(&query);
        self.query = query;
        self.history_limit = HISTORY_PAGE;
        self.cursor = None;
        cx.notify();
    }

    /// Moves from the search field to the first page that it found.
    fn go_to_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // don't wait for the delay after typing
        self._debounce = Task::ready(());
        let query = self.search.read(cx).value().to_string();
        self.set_query(query, cx);
        // open tabs are not searched
        let first = self
            .visible_rows(self.model.read(cx).tablar())
            .into_iter()
            .find(|row| row.page.group_id.is_some());
        if let Some(row) = first {
            window.focus(&self.focus, cx);
            self.show_cursor(row.id, cx);
        }
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Leaves one thing at a time: an edit, the selection, the search.
    fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_group.take().is_some() {
        } else if !self.selection.is_empty() && self.panel == Panel::NewGroup {
            self.panel = Panel::List;
        } else if !self.selection.is_empty() {
            self.clear_selection(cx);
        } else if !self.search.read(cx).value().is_empty() {
            self._debounce = Task::ready(());
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.set_query(String::new(), cx);
        } else {
            self.cursor_visible = false;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn on_toggle_page(&mut self, _: &TogglePage, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.cursor_page(cx) {
            self.toggle(page, cx);
        }
    }

    fn on_open_page(&mut self, _: &OpenPage, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.cursor_page(cx) {
            self.open_pages(vec![page.url], None, cx);
        }
    }

    fn on_open_group(&mut self, _: &OpenGroup, _: &mut Window, cx: &mut Context<Self>) {
        let pages = self
            .cursor_page(cx)
            .and_then(|page| page.group_id)
            .and_then(|id| self.model.read(cx).tablar().group(&id))
            .map(|group| group.pages.clone());
        if let Some(pages) = pages {
            self.open_pages(pages, None, cx);
        }
    }

    fn on_group_selection(
        &mut self,
        _: &GroupSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selection.is_empty() && self.panel == Panel::List {
            self.start_new_group(window, cx);
        }
    }
}

impl Render for TablarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // the keyboard would stop working if a field kept the focus after it disappeared
        let focused = |input: &Entity<InputState>| input.focus_handle(cx).is_focused(window);
        if (self.editing_group.is_none() && focused(&self.title_input))
            || (self.panel == Panel::List && focused(&self.label_input))
        {
            window.focus(&self.focus, cx);
        }

        let model = self.model.clone();
        let tablar = model.read(cx).tablar();
        let theme = cx.theme();
        let (shelf, history) = visible_groups(tablar, &self.query, self.filter);
        let searching = !self.query.trim().is_empty();
        let now = now_ms();

        let browser = self.render_browser(tablar, window.viewport_size().width, now, cx);
        let shelf_section = self.render_shelf(tablar, &shelf, searching, now, cx);
        let history_section = self.render_history(tablar, &history, searching, now, cx);
        let panel = self.render_panel(tablar, cx);
        // the panel shows the message itself
        let toast = self
            .render_toast(cx)
            .filter(|_| panel.is_none())
            .map(|toast| toast.absolute().left_5().bottom_5());
        let search = Input::new(&self.search)
            .large()
            .cleanable(true)
            .prefix(
                Icon::new(IconName::Search)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .when(self.query.is_empty(), |i| {
                i.suffix(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("⌘F"),
                )
            });

        div()
            // "List" turns on the shortcuts that would be in the way while typing
            .key_context(if self.focus.is_focused(window) {
                "Tablar List"
            } else {
                "Tablar"
            })
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_escape))
            .on_action(
                cx.listener(|this, _: &GoToResults, window, cx| this.go_to_results(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CursorDown, _, cx| this.move_cursor(true, false, cx)))
            .on_action(cx.listener(|this, _: &CursorUp, _, cx| this.move_cursor(false, false, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| this.move_cursor(true, true, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| this.move_cursor(false, true, cx)))
            .on_action(cx.listener(Self::on_toggle_page))
            .on_action(cx.listener(Self::on_open_page))
            .on_action(cx.listener(|this, _: &SortByModification, _, cx| {
                this.set_filter(Filter::Modified, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SortByUsage, _, cx| this.set_filter(Filter::Used, cx)),
            )
            .on_action(
                cx.listener(|this, _: &StarredOnly, _, cx| this.set_filter(Filter::Starred, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleShelf, _, cx| {
                this.shelf_expanded = !this.shelf_expanded;
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &Minimize, window, _| window.minimize_window()))
            .on_action(cx.listener(|_, _: &Zoom, window, _| window.zoom_window()))
            // the menu bar greys out what has no handler, so these are only there if they
            // have something to work on
            .when(tablar.last_change().is_some(), |d| {
                d.on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            })
            .when(tablar.can_redo(), |d| {
                d.on_action(cx.listener(|this, _: &Redo, _, cx| this.redo(cx)))
            })
            .when(!self.selection.is_empty(), |d| {
                d.on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selected(cx)))
                    .on_action(cx.listener(Self::on_group_selection))
            })
            .when(self.cursor_visible, |d| {
                d.on_action(cx.listener(Self::on_open_group))
            })
            .when(!tablar.open_windows().is_empty(), |d| {
                d.on_action(cx.listener(|this, _: &ToggleBrowser, _, cx| this.toggle_windows(cx)))
            })
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(
                v_flex().size_full().child(move_area()).child(
                    div()
                        .id("scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        // or else swiping over the browser cards would also scroll the page
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.page_scroll)
                        .child(
                            v_flex()
                                .px_5()
                                // room to scroll the last group above the floating panel
                                .pb(if panel.is_some() {
                                    px(PANEL_SPACE)
                                } else {
                                    px(20.)
                                })
                                .child(browser)
                                .child(div().key_context("Search").child(search))
                                .child(shelf_section)
                                .child(history_section),
                        ),
                ),
            )
            .children(panel)
            .children(toast)
    }
}

/// Where the buttons to close, minimize and zoom the window are. The first one is above the
/// left edge of the cards.
pub const WINDOW_BUTTONS: Point<Pixels> = point(px(20.), px(10.));

/// The margin at the top, with the buttons of the window. Moves the window like a title bar.
fn move_area() -> Div {
    div()
        .flex_none()
        // as much space below the buttons as above
        .h(px(34.))
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

impl TablarView {
    /// The title of a section, with a button to expand it.
    fn section_header(
        &self,
        title: &'static str,
        (id, expanded, what): (&'static str, bool, &'static str),
        on_toggle: impl Fn(&mut Self) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        h_flex()
            .justify_between()
            .items_center()
            .child(section_title(title, cx))
            .child(
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .icon(if expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .label(if expanded {
                        format!("minimize {what}")
                    } else {
                        format!("expand {what}")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_toggle(this);
                        cx.notify();
                    })),
            )
    }
}
