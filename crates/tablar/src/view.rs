//! The Tablar window. Holds UI-only state (selection, filter, what is
//! expanded, which title is being edited) and renders from [`AppModel`].
//! All data changes go through [`AppModel::apply`].

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::IconNamed;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Copy, Input, InputEvent, InputState, Redo, Undo};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::{OpenTab, OpenWindow};
use tablar_core::model::now_ms;
use tablar_core::timefmt::{date_label, time_label};
use tablar_core::{Effects, Group, Tablar, search, urls};

use crate::favicons::FaviconCache;
use crate::menu::{Minimize, Zoom};
use crate::model::{AppModel, ModelEvent};
use crate::{
    CloseWindow, CursorDown, CursorUp, Escape, ExtendDown, ExtendUp, FocusSearch, GoToResults,
    GroupSelection, OpenGroup, OpenPage, SortByModification, SortByUsage, StarredOnly,
    ToggleBrowser, TogglePage, ToggleShelf,
};

const SELECTED: u32 = 0xffea4c;
const OPEN: u32 = 0x58c15e;
/// Yellow looks brighter than the other colors, so its backgrounds are fainter.
const SELECTED_FILL: f32 = 0.1;
/// Shelf and selection panel are cards in a warm grey, with darker rows.
const CARD: u32 = 0x262421;
const CARD_BORDER: u32 = 0x383531;
const CARD_ROW: u32 = 0x1e1c1a;
const ROW_LIMIT: usize = 4;
/// Cuts a row in half, which shows that there is more to scroll to.
const SHELF_HEIGHT: f32 = 190.;
const ROW_HEIGHT: f32 = 30.;
const HISTORY_PAGE: usize = 50;
/// How much of the window the selection panel covers at most.
const PANEL_SPACE: f32 = 300.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Modified,
    Used,
    Starred,
}

/// A selected page. Browser tabs have no group.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Selected {
    group_id: Option<String>,
    url: String,
}

struct Message {
    text: SharedString,
    is_error: bool,
    /// The change it reports. It has an undo button while that is the last change.
    change: Option<u64>,
}

#[derive(PartialEq, Eq)]
enum Panel {
    List,
    NewGroup,
}

/// A page row in the lists, as the keyboard and shift-clicks see it.
struct RowRef {
    id: String,
    page: Selected,
}

/// A page row that is being dragged.
struct DraggedPage {
    page: Selected,
    title: SharedString,
}

/// What follows the pointer while dragging a page.
struct DragLabel {
    title: SharedString,
    /// where the pointer grabbed the row
    offset: Point<Pixels>,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .pl(self.offset.x + px(10.))
            .pt(self.offset.y + px(6.))
            .child(
                div()
                    .max_w(px(300.))
                    .truncate()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_md()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(self.title.clone()),
            )
    }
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
    browser_expanded: bool,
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
            cx.observe(&model, |_, _, cx| cx.notify()),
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
            browser_expanded: false,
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

    // ---- selection -------------------------------------------------------

    fn toggle(&mut self, item: Selected, cx: &mut Context<Self>) {
        if let Some(i) = self.selection.iter().position(|s| *s == item) {
            self.selection.remove(i);
        } else {
            self.selection.push(item);
            self.selection_scroll.scroll_to_bottom();
        }
        if self.selection.is_empty() {
            self.panel = Panel::List;
        }
        cx.notify();
    }

    fn select(&mut self, items: impl IntoIterator<Item = Selected>, cx: &mut Context<Self>) {
        for item in items {
            if !self.selection.contains(&item) {
                self.selection.push(item);
                self.selection_scroll.scroll_to_bottom();
            }
        }
        cx.notify();
    }

    fn select_urls(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        if !urls.is_empty() {
            self.select(
                urls.into_iter().map(|url| Selected {
                    group_id: None,
                    url,
                }),
                cx,
            );
        }
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        self.panel = Panel::List;
        cx.notify();
    }

    fn selected_urls(&self) -> Vec<String> {
        let mut urls: Vec<String> = Vec::new();
        for s in &self.selection {
            if !urls.contains(&s.url) {
                urls.push(s.url.clone());
            }
        }
        urls
    }

    fn selection_pairs(&self) -> Vec<(Option<String>, String)> {
        self.selection
            .iter()
            .map(|s| (s.group_id.clone(), s.url.clone()))
            .collect()
    }

    /// Toggles a row, or with shift selects all rows since the last one.
    fn click_row(&mut self, id: String, page: Selected, shift: bool, cx: &mut Context<Self>) {
        let rows = if shift {
            self.visible_rows(self.model.read(cx).tablar())
        } else {
            Vec::new()
        };
        let position = |id: &String| rows.iter().position(|row| row.id == *id);
        let range = self.cursor.as_ref().and_then(position).zip(position(&id));
        self.cursor = Some(id);
        self.cursor_visible = false;
        match range {
            Some((a, b)) => {
                let range = a.min(b)..=a.max(b);
                let pages: Vec<_> = rows[range].iter().map(|row| row.page.clone()).collect();
                self.select(pages, cx);
            }
            None => self.toggle(page, cx),
        }
    }

    // ---- keyboard --------------------------------------------------------

    /// All page rows on the screen or a scroll away, from top to bottom.
    fn visible_rows(&self, tablar: &Tablar) -> Vec<RowRef> {
        let mut rows = Vec::new();
        if self.browser_expanded {
            for (ix, window) in tablar.open_windows().into_iter().enumerate() {
                rows.extend(window.tabs.into_iter().map(|tab| RowRef {
                    id: tab_row_id(ix, &tab),
                    page: Selected {
                        group_id: None,
                        url: tab.url,
                    },
                }));
            }
        }
        let mut add = |group: &Group, urls: Vec<String>, row_id: fn(&str, &str) -> String| {
            rows.extend(urls.into_iter().map(|url| RowRef {
                id: row_id(&group.id, &url),
                page: Selected {
                    group_id: Some(group.id.clone()),
                    url,
                },
            }));
        };
        let (shelf, history) = visible_groups(tablar, &self.query, self.filter);
        for group in shelf {
            add(group, group.pages.clone(), shelf_row_id);
        }
        for group in history.into_iter().take(self.history_limit) {
            add(group, self.shown_pages(tablar, group), group_row_id);
        }
        rows
    }

    /// The pages of a group that are not behind "+ n more". While searching, the pages
    /// that match best come first.
    fn shown_pages(&self, tablar: &Tablar, group: &Group) -> Vec<String> {
        let mut pages = group.pages.clone();
        if !self.words.is_empty() {
            pages.sort_by_cached_key(|url| {
                std::cmp::Reverse(search::matched_words(&self.words, url, tablar.title(url)))
            });
        }
        if !self.expanded_groups.contains(&group.id) {
            pages.truncate(ROW_LIMIT);
        }
        pages
    }

    fn is_cursor(&self, id: &str) -> bool {
        self.cursor_visible && self.cursor.as_deref() == Some(id)
    }

    fn cursor_page(&self, cx: &App) -> Option<Selected> {
        self.visible_rows(self.model.read(cx).tablar())
            .into_iter()
            .find(|row| self.is_cursor(&row.id))
            .map(|row| row.page)
    }

    fn move_cursor(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let mut rows = self.visible_rows(self.model.read(cx).tablar());
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let current = rows
            .iter()
            .position(|row| Some(&row.id) == self.cursor.as_ref());
        let next = match current {
            Some(i) if down => (i + 1).min(last),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => last,
        };
        if extend {
            let from = rows[current.unwrap_or(next)].page.clone();
            self.select([from, rows[next].page.clone()], cx);
        }
        self.show_cursor(rows.swap_remove(next).id, cx);
    }

    fn show_cursor(&mut self, id: String, cx: &mut Context<Self>) {
        self.cursor = Some(id);
        self.cursor_visible = true;
        self.reveal.set(true);
        cx.notify();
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

    // ---- feedback --------------------------------------------------------

    fn show_message(
        &mut self,
        text: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.show(text.into(), is_error, None, cx);
    }

    fn show(
        &mut self,
        text: SharedString,
        is_error: bool,
        change: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        self.message = Some(Message {
            text,
            is_error,
            change,
        });
        // leave time to notice a mistake
        let time = Duration::from_secs(if change.is_some() { 8 } else { 3 });
        self._message_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                this.message = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Runs a model command; on success shows `success` (if any).
    fn command<R>(
        &mut self,
        cx: &mut Context<Self>,
        success: Option<String>,
        f: impl FnOnce(&mut Tablar) -> anyhow::Result<(R, Effects)>,
    ) -> Option<R> {
        let before = self.model.read(cx).tablar().last_change();
        let result = self.model.update(cx, |m, cx| m.apply(cx, f));
        if result.is_some()
            && let Some(msg) = success
        {
            let after = self.model.read(cx).tablar().last_change();
            self.show(msg.into(), false, after.filter(|_| after != before), cx);
        }
        result
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let undone = self.command(cx, None, |tablar| Ok((tablar.undo()?, Effects::default())));
        self.after_undo(undone.flatten(), "Undid", cx);
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        let redone = self.command(cx, None, |tablar| Ok((tablar.redo()?, Effects::default())));
        self.after_undo(redone.flatten(), "Redid", cx);
    }

    fn after_undo(&mut self, what: Option<&'static str>, done: &str, cx: &mut Context<Self>) {
        let Some(what) = what else {
            return;
        };
        self.show_message(format!("{done}: {what}."), false, cx);
        // selected pages may have left their group
        let tablar = self.model.read(cx).tablar();
        self.selection.retain(|s| {
            s.group_id.as_ref().is_none_or(|id| {
                tablar
                    .group(id)
                    .is_some_and(|group| group.pages.contains(&s.url))
            })
        });
        if self.selection.is_empty() {
            self.panel = Panel::List;
        }
    }

    // ---- commands --------------------------------------------------------

    fn open_pages(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let n = urls.len();
        self.command(
            cx,
            Some(format!("Opened {n} web page{} in browser.", plural(n))),
            |tablar| Ok(((), tablar.open_pages(urls))),
        );
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        self.open_pages(self.selected_urls(), cx);
        self.clear_selection(cx);
    }

    fn shelve(&mut self, url: String, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.shelve(vec![url])?)));
    }

    fn close_tabs(&mut self, tabs: Vec<OpenTab>, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.close_tabs(tabs))));
    }

    fn close_pages(&mut self, urls: &[String], cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.close_pages(urls))));
    }

    fn remove_pages(&mut self, pages: Vec<(String, String)>, cx: &mut Context<Self>) {
        let n = pages.len();
        let removed = self.command(
            cx,
            Some(format!("Removed {n} web page{}.", plural(n))),
            |tablar| Ok(((), tablar.remove_pages(&pages)?)),
        );
        if removed.is_some() {
            self.selection.retain(|s| {
                !pages
                    .iter()
                    .any(|(id, url)| s.group_id.as_ref() == Some(id) && s.url == *url)
            });
        }
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let pages: Vec<(String, String)> = self
            .selection
            .iter()
            .filter_map(|s| Some((s.group_id.clone()?, s.url.clone())))
            .collect();
        self.remove_pages(pages, cx);
        self.clear_selection(cx);
    }

    fn copy_selected(&mut self, cx: &mut Context<Self>) {
        let urls = self.selected_urls();
        cx.write_to_clipboard(ClipboardItem::new_string(urls.join("\n")));
        let n = urls.len();
        self.show_message(format!("Copied {n} URL{}.", plural(n)), false, cx);
        self.clear_selection(cx);
    }

    fn start_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let proposal = self
            .model
            .read(cx)
            .tablar()
            .propose_label(&self.selected_urls());
        self.label_input.update(cx, |input, cx| {
            input.set_value(proposal, window, cx);
            input.focus(window, cx);
        });
        self.panel = Panel::NewGroup;
        cx.notify();
    }

    /// Creates a group from the selection (see [`Tablar::create_group_from`]).
    fn create_group(&mut self, cx: &mut Context<Self>) {
        let label = self.label_input.read(cx).value().trim().to_string();
        if label.is_empty() || self.selection.is_empty() {
            return;
        }
        let selection = self.selection_pairs();
        let created = self.command(cx, Some("Created a new group.".into()), |tablar| {
            Ok(((), tablar.create_group_from(&label, &selection)?.1))
        });
        if created.is_some() {
            self.clear_selection(cx);
        }
    }

    /// See [`Tablar::add_selection_to_group`].
    fn add_selected_to(&mut self, group_id: String, cx: &mut Context<Self>) {
        let selection = self.selection_pairs();
        let added = self.command(cx, Some("Added pages to the group.".into()), |tablar| {
            Ok(((), tablar.add_selection_to_group(&group_id, &selection)?))
        });
        if added.is_some() {
            self.clear_selection(cx);
        }
    }

    /// Puts a dragged page into a group, before another page or at the end.
    fn drop_page(
        &mut self,
        dragged: &Selected,
        to: &str,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let from = dragged.group_id.as_deref();
        let message = (from != Some(to)).then(|| {
            let done = if from.is_some() { "Moved" } else { "Added" };
            let label = self.model.read(cx).tablar().group(to);
            match label.map(|g| g.label.as_str()).unwrap_or_default() {
                "" => format!("{done} the page to the group."),
                label => format!("{done} the page to “{label}”."),
            }
        });
        let moved = self.command(cx, message, |tablar| {
            Ok((
                (),
                tablar.move_page(from, &dragged.url, to, before.as_deref())?,
            ))
        });
        // the page stays selected in its new group
        if moved.is_some() && from.is_some() && from != Some(to) {
            let target = Selected {
                group_id: Some(to.to_owned()),
                url: dragged.url.clone(),
            };
            if self.selection.contains(&target) {
                self.selection.retain(|s| s != dragged);
            } else if let Some(s) = self.selection.iter_mut().find(|s| *s == dragged) {
                *s = target;
            }
        }
    }

    fn set_starred(&mut self, group_id: String, starred: bool, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| {
            Ok(((), tablar.set_starred(&group_id, starred)?))
        });
    }

    fn remove_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let removed = self.command(cx, Some("Removed the group.".into()), |tablar| {
            Ok(((), tablar.remove_group(&group_id)?))
        });
        if removed.is_some() {
            self.selection
                .retain(|s| s.group_id.as_deref() != Some(group_id.as_str()));
        }
    }

    fn edit_title(&mut self, group_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let label = self
            .model
            .read(cx)
            .tablar()
            .group(&group_id)
            .map(|group| group.label.clone())
            .unwrap_or_default();
        self.title_input.update(cx, |input, cx| {
            input.set_value(label, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.editing_group = Some(group_id);
        cx.notify();
    }

    fn commit_title(&mut self, cx: &mut Context<Self>) {
        let Some(group_id) = self.editing_group.take() else {
            return;
        };
        let label = self.title_input.read(cx).value().trim().to_string();
        let unchanged = self
            .model
            .read(cx)
            .tablar()
            .group(&group_id)
            .is_none_or(|group| group.label == label);
        if !unchanged {
            self.command(cx, None, |tablar| {
                Ok(((), tablar.set_label(&group_id, &label)?))
            });
        }
        cx.notify();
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
            self.open_pages(vec![page.url], cx);
        }
    }

    fn on_open_group(&mut self, _: &OpenGroup, _: &mut Window, cx: &mut Context<Self>) {
        let pages = self
            .cursor_page(cx)
            .and_then(|page| page.group_id)
            .and_then(|id| self.model.read(cx).tablar().group(&id))
            .map(|group| group.pages.clone());
        if let Some(pages) = pages {
            self.open_pages(pages, cx);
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

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

// The ids of page rows. A page can be in several places, so they say where it is.

fn tab_row_id(window_ix: usize, tab: &OpenTab) -> String {
    format!("w{window_ix}-t{}", tab.tab_id)
}

fn shelf_row_id(group_id: &str, url: &str) -> String {
    format!("shelf-{group_id}-{url}")
}

fn group_row_id(group_id: &str, url: &str) -> String {
    format!("group-{group_id}-{url}")
}

/// Where a page goes when it is dropped on a row of a group: `true` for below the row.
/// Dragging down within a group puts it below, everything else above.
fn drops_below(group: &Group, dragged: &Selected, url: &str) -> bool {
    let position = |url: &str| group.pages.iter().position(|u| u == url);
    dragged.group_id.as_deref() == Some(group.id.as_str()) && position(&dragged.url) < position(url)
}

/// Which groups the shelf and history sections show.
fn visible_groups<'a>(
    tablar: &'a Tablar,
    query: &str,
    filter: Filter,
) -> (Vec<&'a Group>, Vec<&'a Group>) {
    let groups = if query.trim().is_empty() {
        tablar.groups()
    } else {
        tablar.search(query)
    };
    let shelf = groups
        .iter()
        .copied()
        .filter(|group| !group.is_structured())
        .collect();
    let mut history: Vec<&Group> = match filter {
        Filter::Modified | Filter::Used => groups
            .iter()
            .copied()
            .filter(|group| group.is_structured())
            .collect(),
        Filter::Starred => groups
            .iter()
            .copied()
            .filter(|group| group.is_starred)
            .collect(),
    };
    if filter == Filter::Used {
        history.sort_by_key(|group| std::cmp::Reverse(tablar.last_used(group)));
    }
    (shelf, history)
}

// ---- rendering -------------------------------------------------------------
//
// Layout: a grey browser band on top, then search, shelf and history; rows are one line high with title | URL columns, badges
// as dots that turn into labels (plus actions) on hover; the selection panel
// floats above everything.

/// Where a page row is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Only open tabs, so there are no URL column and no "open" badge.
    Browser,
    Shelf,
    Group,
    Panel,
}

/// A page row to render.
struct Row {
    id: String,
    place: Place,
    page: Selected,
    title: String,
    border: bool,
    actions: Vec<AnyElement>,
}

impl Row {
    fn new(id: String, place: Place, group_id: Option<&str>, url: &str, title: String) -> Self {
        Row {
            id,
            place,
            page: Selected {
                group_id: group_id.map(str::to_owned),
                url: url.to_owned(),
            },
            title,
            border: true,
            actions: Vec::new(),
        }
    }
}

/// The icon of groups that are not starred.
struct Puzzle;

impl IconNamed for Puzzle {
    fn path(self) -> SharedString {
        "icons/puzzle.svg".into()
    }
}

/// A scrollable list inside the scrollable window. gpui scrolls both at once; this makes
/// the window wait until the list is at its end and a new scroll gesture starts.
#[derive(Default)]
struct NestedScroll {
    handle: ScrollHandle,
    last_scrolled: Rc<Cell<Option<Instant>>>,
}

impl NestedScroll {
    /// Events of one gesture, including its momentum, are closer together than this.
    const GESTURE_GAP: Duration = Duration::from_millis(200);

    /// Runs after gpui has scrolled the list and before it scrolls the window.
    fn listener(&self) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
        let handle = self.handle.clone();
        let last_scrolled = self.last_scrolled.clone();
        move |event, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            let after = handle.offset().y;
            let scrolled = is_scrolling(after - delta, after, handle.max_offset().y);
            let same_gesture = last_scrolled
                .get()
                .is_some_and(|at| at.elapsed() < Self::GESTURE_GAP);
            if scrolled || same_gesture {
                last_scrolled.set(Some(Instant::now()));
                cx.stop_propagation();
            }
        }
    }
}

/// Scrolls just enough to bring `bounds` into `view`. Returns how far it moves them.
fn scroll_into(handle: &ScrollHandle, view: Bounds<Pixels>, bounds: Bounds<Pixels>) -> Pixels {
    let distance = if bounds.top() < view.top() {
        view.top() - bounds.top()
    } else if bounds.bottom() > view.bottom() {
        view.bottom() - bounds.bottom()
    } else {
        return px(0.);
    };
    handle.set_offset(handle.offset() + point(px(0.), distance));
    distance
}

/// Whether a list moves between two offsets, which may lie beyond its ends.
fn is_scrolling(before: Pixels, after: Pixels, max: Pixels) -> bool {
    before.clamp(-max, px(0.)) != after.clamp(-max, px(0.))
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

        let browser = self.render_browser(tablar, now, cx);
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
            .when(tablar.is_connected(), |d| {
                d.on_action(cx.listener(|this, _: &ToggleBrowser, _, cx| {
                    this.browser_expanded = !this.browser_expanded;
                    cx.notify();
                }))
            })
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(
                div()
                    .id("scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(
                        v_flex().child(browser).child(
                            v_flex()
                                .px_5()
                                .pt_5()
                                // room to scroll the last group above the floating panel
                                .pb(if panel.is_some() {
                                    px(PANEL_SPACE)
                                } else {
                                    px(20.)
                                })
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

impl TablarView {
    fn section_header(
        &self,
        title: &'static str,
        toggle: Option<(&'static str, bool, &'static str)>,
        on_toggle: impl Fn(&mut Self) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        h_flex()
            .justify_between()
            .items_center()
            .child(section_title(title, cx))
            .children(toggle.map(|(id, expanded, what)| {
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
                    }))
            }))
    }

    fn render_browser(&mut self, tablar: &Tablar, now: i64, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let windows = tablar.open_windows();
        let header = self.section_header(
            "BROWSER",
            (!windows.is_empty()).then_some((
                "browser-toggle",
                self.browser_expanded,
                "browser management",
            )),
            |this| this.browser_expanded = !this.browser_expanded,
            cx,
        );

        let body = if !tablar.is_connected() {
            div()
                .text_color(theme.muted_foreground)
                .child("Start Chrome with the Tablar extension turned on.")
                .into_any_element()
        } else if windows.is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .child("No open windows.")
                .into_any_element()
        } else if !self.browser_expanded {
            h_flex()
                .id("browser-summary")
                .gap_2p5()
                .overflow_hidden()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browser_expanded = true;
                    cx.notify();
                }))
                .children(windows.iter().map(|w| {
                    let n = w.tabs.len();
                    let when = w
                        .last_focused
                        .map(|t| format!(" - {}", time_label(t, now)))
                        .unwrap_or_default();
                    v_flex()
                        .flex_none()
                        .max_w(px(300.))
                        .px_2p5()
                        .py_1p5()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.input)
                        .bg(field_background(cx))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .child(w.title.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .text_color(theme.muted_foreground)
                                .child(dot(OPEN, 10.))
                                .child(
                                    div()
                                        .truncate()
                                        .child(format!("{n} tab{}{when}", plural(n))),
                                ),
                        )
                }))
                .into_any_element()
        } else {
            let mut list = v_flex().gap_3();
            for (ix, w) in windows.into_iter().enumerate() {
                list = list.child(self.render_window(tablar, ix, w, cx));
            }
            list.into_any_element()
        };

        v_flex()
            .gap_4()
            .px_5()
            .pt_6()
            .pb_5()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_window(
        &mut self,
        tablar: &Tablar,
        ix: usize,
        w: OpenWindow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let rows: Vec<AnyElement> = w
            .tabs
            .iter()
            .map(|tab| {
                let close = tab.clone();
                let title = if tab.title.is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                };
                let id = tab_row_id(ix, tab);
                let mut row = Row::new(id.clone(), Place::Browser, None, &tab.url, title);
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
                    action_button(format!("{id}-close"), "close tab", cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tabs(vec![close.clone()], cx);
                        }))
                        .into_any_element(),
                );
                self.render_row(tablar, row, cx)
            })
            .collect();

        let close_all = w.tabs.clone();
        let select_all: Vec<Selected> = w
            .tabs
            .iter()
            .map(|t| Selected {
                group_id: None,
                url: t.url.clone(),
            })
            .collect();
        let buttons = h_flex()
            .gap_2p5()
            .pt_2p5()
            .child(
                Button::new(SharedString::from(format!("close-window-{ix}")))
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label("close window")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.close_tabs(close_all.clone(), cx)),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("select-window-{ix}")))
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label("select all")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select(select_all.clone(), cx)),
                    ),
            );

        let header = h_flex()
            .gap_2()
            .items_center()
            .px(px(5.))
            .pt_1()
            .pb_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .child(w.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child(w.browser_name.clone()),
            );

        v_flex()
            .p_2p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .bg(field_background(cx))
            .child(header)
            .children(rows)
            .child(buttons)
            .into_any_element()
    }

    fn render_shelf(
        &mut self,
        tablar: &Tablar,
        shelf: &[&Group],
        searching: bool,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let header = self.section_header(
            "SHELF",
            Some(("shelf-toggle", self.shelf_expanded, "shelf")),
            |this| this.shelf_expanded = !this.shelf_expanded,
            cx,
        );

        // the padding scrolls with the pages, so a long shelf is cut off by the card
        let mut body = v_flex().gap_1p5().pb_4();
        if shelf.is_empty() {
            body = body.child(div().text_color(theme.muted_foreground).child(if searching {
                "No shelved pages match."
            } else {
                "No pages on the shelf. Shelve open tabs above, or pages with a right-click in the browser."
            }));
        }
        let mut last_label = String::new();
        for group in shelf {
            // ranked search results have no meaningful time order
            if !searching {
                let label = time_label(group.ts_modified, now);
                if label != last_label {
                    body = body.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(label.clone()),
                    );
                    last_label = label;
                }
            }
            let n = group.pages.len();
            let mut rows = Vec::with_capacity(n);
            for (i, url) in group.pages.iter().enumerate() {
                let gid = group.id.clone();
                let page = url.clone();
                let mut row = Row::new(
                    shelf_row_id(&group.id, url),
                    Place::Shelf,
                    Some(&group.id),
                    url,
                    tablar.title(url).to_owned(),
                );
                row.border = i + 1 < n;
                row.actions.push(
                    action_button(format!("{}-remove", row.id), "remove", cx)
                        .toned(Tone::Danger, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_pages(vec![(gid.clone(), page.clone())], cx);
                        }))
                        .into_any_element(),
                );
                rows.push(self.render_row(tablar, row, cx));
            }
            body = body.child(
                v_flex()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(CARD_BORDER))
                    .bg(rgb(CARD_ROW))
                    .overflow_hidden()
                    .children(rows),
            );
        }

        let list = div()
            .id("shelf-list")
            .when(!self.shelf_expanded, |d| {
                d.max_h(px(SHELF_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&self.shelf_scroll.handle)
                    .on_scroll(self.shelf_scroll.listener())
            })
            .child(body);

        v_flex()
            .gap_3()
            .mt_6()
            .px_4()
            .pt_4()
            .rounded_xl()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD))
            .overflow_hidden()
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn render_history(
        &mut self,
        tablar: &Tablar,
        history: &[&Group],
        searching: bool,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let filter_button =
            |id: &'static str, label: &'static str, filter: Filter, current: Filter| {
                let b = Button::new(id).xsmall().label(label).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.set_filter(filter, cx);
                    },
                ));
                if filter == current {
                    b.toned(Tone::Strong, cx)
                } else {
                    b.ghost()
                }
            };
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(section_title("HISTORY", cx))
            .child(
                h_flex()
                    .gap_1()
                    .child(filter_button(
                        "filter-modified",
                        "↓ by modification",
                        Filter::Modified,
                        self.filter,
                    ))
                    .child(filter_button(
                        "filter-used",
                        "↓ by usage",
                        Filter::Used,
                        self.filter,
                    ))
                    .child(filter_button(
                        "filter-starred",
                        "★ starred",
                        Filter::Starred,
                        self.filter,
                    )),
            );

        // the hidden buttons of each group add to the gap
        let mut body = v_flex().gap_4();
        if history.is_empty() {
            let text = if searching {
                "No curated groups match."
            } else if tablar.groups().is_empty() {
                "No curated groups yet. Select pages and group them to start."
            } else {
                "No curated groups found."
            };
            body = body.child(div().text_color(theme.muted_foreground).child(text));
        }
        for group in history.iter().take(self.history_limit) {
            body = body.child(self.render_group(tablar, group, now, cx));
        }
        if history.len() > self.history_limit {
            let hidden = history.len() - self.history_limit;
            body = body.child(
                Button::new("history-more")
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label(format!("show more ({hidden} remaining)"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_limit += HISTORY_PAGE;
                        cx.notify();
                    })),
            );
        }

        v_flex()
            .gap_5()
            .pt_10()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_group(
        &mut self,
        tablar: &Tablar,
        group: &Group,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = group.id.clone();
        let n = group.pages.len();

        let title: AnyElement =
            if self.editing_group.as_deref() == Some(id.as_str()) {
                div()
                    .flex_1()
                    .child(Input::new(&self.title_input).small())
                    .into_any_element()
            } else {
                let gid = id.clone();
                let empty = group.label.is_empty();
                div()
                    .id(SharedString::from(format!("title-{id}")))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_text()
                    .when(empty, |d| {
                        d.italic()
                            .text_color(theme.muted_foreground)
                            .child("describe this group")
                    })
                    .when(!empty, |d| {
                        d.text_lg().font_weight(FontWeight::BOLD).child(highlighted(
                            group.label.clone(),
                            &self.words,
                            cx,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_title(gid.clone(), window, cx)
                    }))
                    .into_any_element()
            };

        let starred = group.is_starred;
        let gid = id.clone();
        let star = Button::new(SharedString::from(format!("star-{id}")))
            .ghost()
            .xsmall()
            .icon(if starred {
                Icon::new(IconName::Star).text_color(rgb(SELECTED))
            } else {
                Icon::new(Puzzle).text_color(theme.muted_foreground)
            })
            .tooltip(if starred {
                "unstar group"
            } else {
                "star group"
            })
            .on_click(
                cx.listener(move |this, _, _, cx| this.set_starred(gid.clone(), !starred, cx)),
            );
        let header = group_header(cx).child(star).child(title).child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(date_label(group.ts_modified, now)),
        );

        let expanded = self.expanded_groups.contains(&id);
        let mut has_cursor = false;
        let rows: Vec<AnyElement> = self
            .shown_pages(tablar, group)
            .iter()
            .map(|url| {
                let row = Row::new(
                    group_row_id(&id, url),
                    Place::Group,
                    Some(&id),
                    url,
                    tablar.title(url).to_owned(),
                );
                has_cursor |= self.is_cursor(&row.id);
                self.render_row(tablar, row, cx)
            })
            .collect();
        let toggle_rows = (n > ROW_LIMIT).then(|| {
            let gid = id.clone();
            div()
                .id(SharedString::from(format!("rows-{id}")))
                .mt_1p5()
                .text_color(theme.muted_foreground)
                .underline()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(if expanded {
                    "show less".to_owned()
                } else {
                    format!("+ {} more", n - ROW_LIMIT)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_groups.remove(&gid) {
                        this.expanded_groups.insert(gid.clone());
                    }
                    cx.notify();
                }))
        });

        let gid = id.clone();
        let add_selected = (!self.selection.is_empty()).then(|| {
            Button::new(SharedString::from(format!("add-{id}")))
                .small()
                .toned(Tone::Selected, cx)
                .label("add selected")
                .on_click(cx.listener(move |this, _, _, cx| this.add_selected_to(gid.clone(), cx)))
        });
        let urls = group.pages.clone();
        let open = Button::new(SharedString::from(format!("open-{id}")))
            .small()
            .toned(Tone::Quiet, cx)
            .label(format!("open tab{}", plural(n)))
            .on_click(cx.listener(move |this, _, _, cx| this.open_pages(urls.clone(), cx)));
        let pages: Vec<Selected> = group
            .pages
            .iter()
            .map(|u| Selected {
                group_id: Some(id.clone()),
                url: u.clone(),
            })
            .collect();
        let select = Button::new(SharedString::from(format!("select-{id}")))
            .small()
            .toned(Tone::Quiet, cx)
            .label(if n > 1 { "select all" } else { "select" })
            .on_click(cx.listener(move |this, _, _, cx| this.select(pages.clone(), cx)));
        let close = group.pages.iter().any(|u| tablar.is_open(u)).then(|| {
            let pages = group.pages.clone();
            Button::new(SharedString::from(format!("close-{id}")))
                .small()
                .toned(Tone::Quiet, cx)
                .label(format!("close open tab{}", plural(n)))
                .on_click(cx.listener(move |this, _, _, cx| this.close_pages(&pages, cx)))
        });
        let gid = id.clone();
        let remove = Button::new(SharedString::from(format!("remove-group-{id}")))
            .small()
            .toned(Tone::Danger, cx)
            .label("remove group")
            .on_click(cx.listener(move |this, _, _, cx| this.remove_group(gid.clone(), cx)));

        let hover_group = SharedString::from(format!("group-{id}"));
        let buttons = h_flex().gap_2p5().pt_2p5().children(add_selected).child(
            h_flex()
                .flex_1()
                .gap_2p5()
                .when(!has_cursor, |b| {
                    b.opacity(0.)
                        .group_hover(hover_group.clone(), |s| s.opacity(1.))
                })
                .child(open)
                .child(select)
                .children(close)
                .child(div().flex_1())
                .child(remove),
        );

        let to = id.clone();
        let target = id.clone();
        v_flex()
            .id(SharedString::from(format!("drop-{id}")))
            .group(hover_group)
            .rounded_md()
            .drag_over::<DraggedPage>(move |style, dragged, _, cx| {
                if dragged.page.group_id.as_deref() == Some(target.as_str()) {
                    style
                } else {
                    style.bg(cx.theme().foreground.opacity(0.05))
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
                if dragged.page.group_id.as_deref() != Some(to.as_str()) {
                    this.drop_page(&dragged.page, &to, None, cx);
                }
            }))
            .child(header)
            .children(rows)
            .children(toggle_rows)
            .child(buttons)
            .into_any_element()
    }

    /// A one-line page row: favicon | title | URL. Badges are dots that turn
    /// into labels on hover, next to the row's actions. Clicking toggles selection.
    fn render_row(&mut self, tablar: &Tablar, mut row: Row, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = self.selection.contains(&row.page);
        let show_url = row.place != Place::Browser;
        let (surface, line): (Hsla, Hsla) = match row.place {
            Place::Browser => (field_background(cx), theme.border),
            Place::Shelf | Place::Panel => (rgb(CARD_ROW).into(), rgb(CARD_BORDER).into()),
            Place::Group => (theme.background, theme.border),
        };
        let open = show_url && tablar.is_open(&row.page.url);
        let cursor = row.place != Place::Panel && self.is_cursor(&row.id);
        // in the panel, all rows are selected
        let (background, hover) = if selected && row.place != Place::Panel {
            let yellow = Hsla::from(rgb(SELECTED));
            (yellow.opacity(0.07), yellow.opacity(0.12))
        } else {
            (transparent_black(), theme.list_hover)
        };
        let muted = theme.muted_foreground;
        let globe = move || {
            Icon::new(IconName::Globe)
                .small()
                .text_color(muted)
                .into_any_element()
        };
        let icon: AnyElement = match tablar
            .favicon(&row.page.url)
            .and_then(|f| self.favicons.get(&f))
        {
            // some favicons are valid for browsers but not for gpui's decoder
            Some(image) => img(image)
                .size_4()
                .flex_none()
                .with_fallback(globe)
                .into_any_element(),
            None => globe(),
        };

        if show_url {
            let page = row.page.url.clone();
            let action = if open {
                action_button(format!("{}-close", row.id), "close tab", cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_pages(std::slice::from_ref(&page), cx);
                    },
                ))
            } else {
                action_button(format!("{}-open", row.id), "open tab", cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_pages(vec![page.clone()], cx);
                    },
                ))
            };
            row.actions.insert(0, action.into_any_element());
        }

        let mut badges: Vec<(&'static str, u32)> = Vec::new();
        if selected {
            badges.push(("selected", SELECTED));
        }
        if open {
            badges.push(("open", OPEN));
        }

        let hover_group = SharedString::from(format!("row-{}", row.id));
        let words = &self.words;
        let cell = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(5.))
                .truncate()
                .child(highlighted(text, words, cx))
        };
        let url = urls::without_protocol(&row.page.url).to_owned();
        let dragged = DraggedPage {
            page: row.page.clone(),
            title: row.title.clone().into(),
        };
        // the rows are not in the order of the group while searching
        let drop_target =
            (row.place == Place::Group && self.words.is_empty()).then(|| row.page.clone());
        let id = row.id.clone();
        let page = row.page;

        div()
            .id(SharedString::from(row.id))
            .debug_selector(|| id.clone())
            .group(hover_group.clone())
            .relative()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .when(row.border, |r| r.border_b_1().border_color(line))
            .cursor_pointer()
            .bg(if cursor { hover } else { background })
            .hover(|s| s.bg(hover))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if row.place == Place::Panel {
                    this.toggle(page.clone(), cx);
                } else {
                    this.click_row(id.clone(), page.clone(), event.modifiers().shift, cx);
                }
            }))
            .when(row.place != Place::Panel, |r| {
                r.on_drag(dragged, |dragged, offset, _, cx| {
                    let title = dragged.title.clone();
                    cx.new(|_| DragLabel { title, offset })
                })
            })
            .when_some(drop_target, |r, target| self.drop_zone(r, target, cx))
            .when(cursor, |r| r.child(self.cursor_mark(row.place, cx)))
            .child(
                div()
                    .flex_none()
                    .w(px(ROW_HEIGHT))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .child(cell(row.title).when(show_url, |c| c.border_r_1().border_color(line)))
                    .when(show_url, |r| {
                        r.child(cell(url).text_color(theme.muted_foreground))
                    }),
            )
            // badge dots, hidden while hovering
            .when(!badges.is_empty(), |r| {
                r.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .pr_1p5()
                        .gap_1p5()
                        .items_center()
                        .group_hover(hover_group.clone(), |s| s.opacity(0.))
                        .children(badges.iter().map(|(_, color)| dot(*color, 12.))),
                )
            })
            // badge labels and actions, shown while hovering
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .bg(surface)
                    .opacity(0.)
                    .group_hover(hover_group, |s| s.opacity(1.))
                    .child(
                        h_flex()
                            .h_full()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .bg(hover)
                            .children(badges.iter().map(|(text, color)| badge(text, *color)))
                            .children(row.actions),
                    ),
            )
            .into_any_element()
    }

    /// Lets pages be dropped above or below the row of `target`.
    fn drop_zone(&self, row: Stateful<Div>, target: Selected, cx: &Context<Self>) -> Stateful<Div> {
        let group_id = target.group_id.unwrap_or_default();
        let url = target.url;
        let model = self.model.clone();
        let (gid, page) = (group_id.clone(), url.clone());
        row.drag_over::<DraggedPage>(move |style, dragged, _, cx| {
            let below = model
                .read(cx)
                .tablar()
                .group(&gid)
                .is_some_and(|group| drops_below(group, &dragged.page, &page));
            let style = style.border_color(cx.theme().foreground);
            if below {
                style.border_b_2()
            } else {
                style.border_b_0().border_t_2()
            }
        })
        .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
            let Some(group) = this.model.read(cx).tablar().group(&group_id) else {
                return;
            };
            let before = if drops_below(group, &dragged.page, &url) {
                let mut after = group.pages.iter().skip_while(|u| **u != url).skip(1);
                after.next().cloned()
            } else {
                Some(url.clone())
            };
            this.drop_page(&dragged.page, &group_id, before, cx);
        }))
    }

    /// The bar on the left of the row that the keyboard has reached. Scrolls it into view.
    fn cursor_mark(&self, place: Place, cx: &Context<Self>) -> impl IntoElement + use<> {
        let reveal = self.reveal.clone();
        let page = self.page_scroll.clone();
        let shelf = (place == Place::Shelf && !self.shelf_expanded)
            .then(|| self.shelf_scroll.handle.clone());
        let covered = px(if self.selection.is_empty() {
            0.
        } else {
            PANEL_SPACE
        });
        canvas(
            move |bounds, window, _| {
                if !reveal.take() {
                    return;
                }
                let mut row = bounds;
                if let Some(shelf) = shelf {
                    row.origin.y += scroll_into(&shelf, shelf.bounds(), row);
                }
                let mut view = page.bounds();
                view.size.height -= covered;
                // also show what is around it, like the title of its group
                let around = px(50.);
                row.origin.y -= around;
                row.size.height += around * 2.;
                scroll_into(&page, view, row);
                window.request_animation_frame();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(2.))
        .bg(cx.theme().foreground)
    }

    /// The selection floats above the lists.
    fn render_panel(&mut self, tablar: &Tablar, cx: &Context<Self>) -> Option<AnyElement> {
        if self.selection.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let n = self.selection.len();
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(section_title(format!("Selected ({n})"), cx))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("panel-close")
                            .ghost()
                            .xsmall()
                            .label("close")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
                    .child(kbd("esc", cx)),
            );

        let rows: Vec<AnyElement> = self
            .selection
            .clone()
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let title = tablar.title(&s.url).to_owned();
                let id = format!("sel-{}-{}", s.group_id.as_deref().unwrap_or("-"), s.url);
                let mut row = Row::new(id, Place::Panel, s.group_id.as_deref(), &s.url, title);
                row.border = i + 1 < n;
                self.render_row(tablar, row, cx)
            })
            .collect();
        let list = div()
            .id("selection-list")
            .max_h(px(5. * ROW_HEIGHT + 2.))
            .overflow_y_scroll()
            .track_scroll(&self.selection_scroll)
            .rounded_md()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD_ROW))
            .child(v_flex().children(rows));

        let controls = match self.panel {
            Panel::List => {
                let many = self.selected_urls().len() > 1;
                h_flex()
                    .gap_2p5()
                    .flex_wrap()
                    .child(
                        Button::new("panel-group")
                            .small()
                            .toned(Tone::Strong, cx)
                            .icon(IconName::Plus)
                            .label("group")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_new_group(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("panel-open")
                            .small()
                            .toned(Tone::Quiet, cx)
                            .label(if many { "open tabs" } else { "open tab" })
                            .on_click(cx.listener(|this, _, _, cx| this.open_selected(cx))),
                    )
                    .child(
                        Button::new("panel-copy")
                            .small()
                            .toned(Tone::Quiet, cx)
                            .icon(IconName::Copy)
                            .label(if many { "copy URLs" } else { "copy URL" })
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selected(cx))),
                    )
                    .when(self.selection.iter().any(|s| s.group_id.is_some()), |h| {
                        h.child(
                            Button::new("panel-remove")
                                .small()
                                .toned(Tone::Danger, cx)
                                .label(if many { "remove all" } else { "remove" })
                                .on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx))),
                        )
                    })
                    .into_any_element()
            }
            Panel::NewGroup => {
                let tag = |text: &'static str| {
                    div()
                        .flex_none()
                        .w(px(44.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.muted_foreground)
                        .child(text)
                };
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(tag("new"))
                            .child(div().flex_1().child(Input::new(&self.label_input)))
                            .child(
                                Button::new("panel-create")
                                    .toned(Tone::Strong, cx)
                                    .label("create")
                                    .on_click(cx.listener(|this, _, _, cx| this.create_group(cx))),
                            )
                            .child(
                                Button::new("panel-cancel")
                                    .ghost()
                                    .label("cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.panel = Panel::List;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex().gap_2().items_center().child(tag("add")).child(
                            div().text_color(theme.muted_foreground).child(
                                "use the \"add selected\" button to append to existing groups",
                            ),
                        ),
                    )
                    .into_any_element()
            }
        };

        let card = v_flex()
            .id("selection-panel")
            // swallow clicks so they don't reach the rows underneath
            .on_click(|_, _, cx| cx.stop_propagation())
            .occlude()
            .w_full()
            .max_w(px(900.))
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(CARD_BORDER))
            .bg(rgb(CARD))
            .shadow_2xl()
            .child(header)
            .child(list)
            .child(controls);

        // a shade between the lists and the panel makes it stand out
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pt_10()
                .px(relative(0.08))
                .pb_5()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(black().opacity(0.), 0.),
                    linear_color_stop(black().opacity(0.75), 0.35),
                ))
                .children(self.render_toast(cx))
                .child(card)
                .into_any_element(),
        )
    }

    fn render_toast(&self, cx: &Context<Self>) -> Option<Div> {
        let message = self.message.as_ref()?;
        let theme = cx.theme();
        let (text, border) = if message.is_error {
            (theme.button_danger_foreground, theme.danger.opacity(0.5))
        } else {
            (theme.foreground, rgb(CARD_BORDER).into())
        };
        let can_undo = message.change.is_some()
            && message.change == self.model.read(cx).tablar().last_change();
        Some(
            h_flex()
                .occlude()
                .gap_3()
                .items_center()
                .max_w(px(500.))
                .px_4()
                .py_2p5()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .shadow_lg()
                .bg(rgb(CARD))
                .text_color(text)
                .child(div().min_w_0().child(message.text.clone()))
                .when(can_undo, |toast| {
                    toast.child(
                        action_button("undo".into(), "undo", cx)
                            .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                    )
                }),
        )
    }
}

/// Text with the words of the search marked.
fn highlighted(text: String, words: &[String], cx: &App) -> StyledText {
    let theme = cx.theme();
    let style = HighlightStyle {
        color: Some(theme.foreground),
        background_color: Some(theme.foreground.opacity(0.22)),
        ..Default::default()
    };
    let matches = search::match_ranges(words, &text);
    StyledText::new(text).with_highlights(matches.into_iter().map(|range| (range, style)))
}

fn section_title(text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// The background of the search field, but opaque.
fn field_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme.background.blend(theme.input_background())
}

/// The line above a group's rows: icon, title, details.
fn group_header(cx: &App) -> Div {
    h_flex()
        .gap_2()
        .items_center()
        .px(px(5.))
        .py(px(9.))
        .border_b_1()
        .border_color(cx.theme().border)
}

/// The small buttons revealed when hovering a row.
fn action_button(id: String, label: &'static str, cx: &App) -> Button {
    Button::new(SharedString::from(id))
        .xsmall()
        .label(label)
        .toned(Tone::Quiet, cx)
}

/// How much a button stands out. All of them are see-through and have no outline.
enum Tone {
    Quiet,
    /// the main action, or the current choice
    Strong,
    /// acts on the selected pages
    Selected,
    Danger,
}

trait Toned {
    fn toned(self, tone: Tone, cx: &App) -> Self;
}

impl Toned for Button {
    fn toned(self, tone: Tone, cx: &App) -> Self {
        let theme = cx.theme();
        let (color, text, fill) = match tone {
            Tone::Quiet => (theme.foreground, theme.foreground, 0.06),
            Tone::Strong => (theme.foreground, theme.foreground, 0.12),
            Tone::Selected => (rgb(SELECTED).into(), rgb(SELECTED).into(), SELECTED_FILL),
            Tone::Danger => (theme.danger, theme.button_danger_foreground, 0.2),
        };
        self.custom(
            ButtonCustomVariant::new(cx)
                // the kit draws this at 20%
                .color(color.opacity(fill * 5.))
                .foreground(text)
                .hover(color.opacity(fill * 1.6))
                .active(color.opacity(fill * 2.)),
        )
        .border_0()
    }
}

fn dot(color: u32, size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(rgb(color).opacity(if color == SELECTED { 0.35 } else { 0.5 }))
}

fn badge(text: &'static str, color: u32) -> impl IntoElement {
    let fill = if color == SELECTED {
        SELECTED_FILL
    } else {
        0.2
    };
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(color))
        .bg(rgb(color).opacity(fill))
        .child(text)
}

fn kbd(text: &'static str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(theme.foreground.opacity(0.2))
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::{Copy, Redo, Undo};
    use gpui_kit::{
        Action, Entity, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
        VisualTestContext, point, px, size,
    };
    use tablar_core::config::Config;
    use tablar_core::store::Store;
    use tablar_core::{Tablar, server};

    use super::{NestedScroll, TablarView, is_scrolling};
    use crate::model::AppModel;

    #[test]
    fn a_list_scrolls_only_between_its_ends() {
        let scrolling = |before, after| is_scrolling(px(before), px(after), px(100.));
        assert!(scrolling(0., -10.));
        assert!(scrolling(-95., -120.), "the last bit");
        assert!(!scrolling(-100., -110.), "at the bottom");
        assert!(!scrolling(-110., -120.), "several events in one frame");
        assert!(!scrolling(0., 10.), "at the top");
        assert!(!is_scrolling(px(0.), px(-10.), px(0.)), "nothing to scroll");
    }

    fn open_view(
        tablar: Tablar,
        cx: &mut TestAppContext,
    ) -> (Entity<TablarView>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys(crate::shortcuts());
        });
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let (handle, events) = server::spawn(port).unwrap();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let model =
                gpui_kit::AppContext::new(cx, |cx| AppModel::new(tablar, handle, events, cx));
            let view = TablarView::new(model, window, cx);
            window.focus(&view.focus, cx);
            view
        });
        cx.simulate_resize(size(px(760.), px(860.)));
        cx.run_until_parked();
        (view, cx)
    }

    #[gpui_kit::test]
    fn grouping_keeps_the_order_of_the_selection(cx: &mut TestAppContext) {
        let tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
        let (view, cx) = open_view(tablar, cx);
        let urls: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let grouped = view.update_in(cx, |view, window, cx| {
            view.select_urls(urls.clone(), cx);
            view.start_new_group(window, cx);
            view.label_input
                .update(cx, |input, cx| input.set_value("trip", window, cx));
            view.create_group(cx);
            view.model.read(cx).tablar().groups()[0].pages.clone()
        });
        assert_eq!(grouped, urls);
    }

    /// Two groups; the one with a, b, c is first.
    fn two_groups() -> Tablar {
        let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
        let urls = |names: &[&str]| names.iter().map(|n| format!("https://{n}.com")).collect();
        let (id, _) = tablar
            .create_group("first", urls(&["a", "b", "c"]))
            .unwrap();
        tablar.create_group("second", urls(&["x", "y"])).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        tablar.add_to_group(&id, urls(&["d"])).unwrap();
        tablar.finish_change();
        tablar
    }

    /// The names of the selected pages, e.g. "a b".
    fn selected(view: &Entity<TablarView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| names(&view.selected_urls()))
    }

    fn names(urls: &[String]) -> String {
        let names = urls.iter().map(|u| u.trim_start_matches("https://"));
        let names: Vec<_> = names.map(|u| u.trim_end_matches(".com")).collect();
        names.join(" ")
    }

    #[gpui_kit::test]
    fn the_keyboard_searches_selects_and_groups(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        cx.simulate_keystrokes("down down space shift-down shift-down");
        assert_eq!(selected(&view, cx), "b c d");
        cx.simulate_keystrokes("escape");
        assert_eq!(selected(&view, cx), "");

        // the search applies at once, and a space in it is just a space
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("second y");
        cx.simulate_keystrokes("down space");
        assert_eq!(selected(&view, cx), "y", "the best match comes first");
        cx.simulate_keystrokes("cmd-g");
        cx.simulate_input("new group");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |view, cx| {
            let group = view.model.read(cx).tablar().groups()[0].clone();
            assert_eq!(
                (group.label.as_str(), names(&group.pages)),
                ("new group", "y".into())
            );
        });

        // the shortcuts still work after the field for the label is gone
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |view, _| assert_eq!(view.query, ""));
        cx.simulate_keystrokes("down space");
        assert_eq!(selected(&view, cx), "y");
    }

    #[gpui_kit::test]
    fn escape_leaves_the_label_before_the_selection(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        cx.simulate_keystrokes("down space cmd-g escape");
        assert_eq!(selected(&view, cx), "a");
        cx.simulate_keystrokes("down space");
        assert_eq!(selected(&view, cx), "a b");
    }

    #[gpui_kit::test]
    fn only_actions_on_the_selection_clear_it(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        cx.simulate_keystrokes("down space down space");
        view.update(cx, |view, cx| {
            let id = view.model.read(cx).tablar().groups()[0].id.clone();
            let url = |name: &str| format!("https://{name}.com");
            view.open_pages(vec![url("x")], cx);
            assert_eq!(names(&view.selected_urls()), "a b");
            view.show_message("error", true, cx);
            assert_eq!(names(&view.selected_urls()), "a b");
            view.remove_pages(vec![(id, url("a"))], cx);
            assert_eq!(names(&view.selected_urls()), "b", "a is gone");
            view.open_selected(cx);
            assert!(view.selection.is_empty() && view.message.is_some());
        });
    }

    #[gpui_kit::test]
    fn removing_a_group_can_be_undone(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        let count = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.model.read(cx).tablar().groups().len())
        };
        let offers_undo = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                view.message.as_ref().unwrap().change.is_some()
            })
        };
        view.update(cx, |view, cx| {
            let id = view.model.read(cx).tablar().groups()[0].id.clone();
            view.remove_group(id, cx);
        });
        assert_eq!((count(cx), offers_undo(cx)), (1, true));
        cx.simulate_keystrokes("cmd-z");
        assert_eq!((count(cx), offers_undo(cx)), (2, false));
        cx.simulate_keystrokes("down space");
        assert_eq!(selected(&view, cx), "a", "it is back in its place");
        cx.simulate_keystrokes("cmd-shift-z");
        assert_eq!(count(cx), 1);
        assert_eq!(selected(&view, cx), "", "the page is gone");

        // opening pages changes nothing that could be undone
        view.update(cx, |view, cx| {
            view.open_pages(vec!["https://x.com".into()], cx)
        });
        assert!(!offers_undo(cx));

        // the menu greys out what can't be done
        let available = |cx: &mut VisualTestContext, action: &dyn Action| {
            cx.update(|window, cx| window.is_action_available(action, cx))
        };
        assert!(available(cx, &Undo) && !available(cx, &Redo));
        assert!(!available(cx, &Copy));
        cx.simulate_keystrokes("down space");
        assert!(available(cx, &Copy));
        cx.simulate_keystrokes("cmd-c");
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("https://x.com"));

        // in a text field, the shortcut is about the text
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("x");
        cx.simulate_keystrokes("cmd-z");
        assert_eq!(count(cx), 1);
    }

    #[gpui_kit::test]
    fn shift_click_selects_a_range(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        view.update(cx, |view, cx| {
            let mut rows = view.visible_rows(view.model.read(cx).tablar());
            assert_eq!(rows.len(), 6);
            let last = rows.swap_remove(3);
            let first = rows.swap_remove(1);
            view.click_row(last.id, last.page, false, cx);
            view.click_row(first.id, first.page, true, cx);
        });
        assert_eq!(selected(&view, cx), "d b c");
    }

    #[gpui_kit::test]
    fn dragging_reorders_and_moves_pages(cx: &mut TestAppContext) {
        let (view, cx) = open_view(two_groups(), cx);
        let groups = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| {
                let groups = view.model.read(cx).tablar().groups();
                groups.iter().map(|g| names(&g.pages)).collect::<Vec<_>>()
            })
        };
        let drag = |cx: &mut VisualTestContext, from: &str, to: &str| {
            let at = |cx: &mut VisualTestContext, name: &str| {
                let id = view.read_with(cx, |view, cx| {
                    let rows = view.visible_rows(view.model.read(cx).tablar());
                    let row = rows
                        .into_iter()
                        .find(|r| names(std::slice::from_ref(&r.page.url)) == name);
                    row.unwrap().id
                });
                cx.debug_bounds(Box::leak(id.into_boxed_str()))
                    .unwrap()
                    .center()
            };
            let (from, to) = (at(cx, from), at(cx, to));
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            for position in [from + point(px(0.), px(5.)), to] {
                cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
            }
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
            cx.run_until_parked();
        };
        drag(cx, "a", "c");
        assert_eq!(groups(cx), ["b c a d", "x y"], "down: below");
        drag(cx, "d", "b");
        assert_eq!(groups(cx), ["d b c a", "x y"], "up: above");
        drag(cx, "b", "y");
        assert_eq!(groups(cx), ["x b y", "d c a"], "into another group");
        assert_eq!(selected(&view, cx), "", "a drag is not a click");
    }

    #[gpui_kit::test]
    fn scrolling_the_shelf_does_not_scroll_the_window(cx: &mut TestAppContext) {
        let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
        tablar
            .shelve(
                (0..30)
                    .map(|i| format!("https://example.com/{i}"))
                    .collect(),
            )
            .unwrap();
        for i in 0..30 {
            let urls = vec![format!("https://a.com/{i}"), format!("https://b.com/{i}")];
            tablar.create_group("group", urls).unwrap();
        }
        let (view, cx) = open_view(tablar, cx);

        let shelf = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.shelf_scroll.handle.clone())
        };
        let scroll = |cx: &mut VisualTestContext, dy: Pixels| {
            let position = shelf(cx).bounds().center();
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), dy)),
                ..Default::default()
            });
            cx.run_until_parked();
        };
        // the shelf moves up on the screen when the window scrolls
        let top = shelf(cx).bounds().top();
        let end = shelf(cx).max_offset().y;
        assert!(end > px(100.), "the shelf has something to scroll");

        scroll(cx, px(-50.));
        assert_eq!(shelf(cx).offset().y, px(-50.));
        assert_eq!(shelf(cx).bounds().top(), top);

        // reaching the end within the same gesture does not move the window either
        scroll(cx, -end);
        scroll(cx, px(-50.));
        assert_eq!(shelf(cx).offset().y, -end);
        assert_eq!(shelf(cx).bounds().top(), top);

        // a new gesture at the end does
        std::thread::sleep(NestedScroll::GESTURE_GAP * 2);
        scroll(cx, px(-50.));
        assert_eq!(shelf(cx).bounds().top(), top - px(50.));
    }
}
