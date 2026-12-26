//! The tablar window. Holds UI-only state (selection, filter, what is
//! expanded, which title is being edited) and renders from [`AppModel`].
//! All data changes go through [`AppModel::apply`].

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::IconNamed;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::OpenWindow;
use tablar_core::model::now_ms;
use tablar_core::protocol::CloseTabRequest;
use tablar_core::timefmt::{date_string, time_label};
use tablar_core::{Effects, Group, Tablar, urls};

use crate::favicons::FaviconCache;
use crate::model::{AppModel, ModelEvent};
use crate::{ClearSelection, CloseWindow, FocusSearch};

const SELECTED: u32 = 0xffea4c;
const OPEN: u32 = 0x58c15e;
const ROW_LIMIT: usize = 4;
const SHELF_HEIGHT: f32 = 170.;
const ROW_HEIGHT: f32 = 30.;
const HISTORY_PAGE: usize = 50;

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
    filter: Filter,
    selection: Vec<Selected>,
    panel: Panel,
    message: Option<(SharedString, bool)>,
    browser_expanded: bool,
    shelf_expanded: bool,
    expanded_groups: HashSet<String>,
    history_limit: usize,
    editing_group: Option<String>,
    favicons: FaviconCache,
    scroll: ScrollHandle,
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
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    let value = input.read(cx).value().to_string();
                    // debounce like the legacy search bar
                    this._debounce = cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.query = value;
                            this.history_limit = HISTORY_PAGE;
                            cx.notify();
                        });
                    });
                }
            }),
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
            scroll: ScrollHandle::new(),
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

    fn is_selected(&self, group_id: Option<&str>, url: &str) -> bool {
        self.selection
            .iter()
            .any(|s| s.group_id.as_deref() == group_id && s.url == url)
    }

    fn toggle(&mut self, group_id: Option<String>, url: String, cx: &mut Context<Self>) {
        let item = Selected { group_id, url };
        if let Some(i) = self.selection.iter().position(|s| *s == item) {
            self.selection.remove(i);
        } else {
            self.selection.push(item);
            self.message = None;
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
            }
        }
        self.message = None;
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
        for s in self.selection.iter().rev() {
            if !urls.contains(&s.url) {
                urls.push(s.url.clone());
            }
        }
        urls
    }

    fn selection_pairs(&self) -> Vec<(Option<String>, String)> {
        self.selection
            .iter()
            .rev()
            .map(|s| (s.group_id.clone(), s.url.clone()))
            .collect()
    }

    // ---- feedback --------------------------------------------------------

    fn show_message(
        &mut self,
        text: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.selection.clear();
        self.panel = Panel::List;
        self.message = Some((text.into(), is_error));
        self._message_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.message = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Runs a model command; on success shows `success` (if any) and clears the selection.
    fn command<R>(
        &mut self,
        cx: &mut Context<Self>,
        success: Option<String>,
        f: impl FnOnce(&mut Tablar) -> anyhow::Result<(R, Effects)>,
    ) -> Option<R> {
        let result = self.model.update(cx, |m, cx| m.apply(cx, f));
        if result.is_some()
            && let Some(msg) = success
        {
            self.show_message(msg, false, cx);
        }
        result
    }

    // ---- commands --------------------------------------------------------

    fn open_pages(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let n = urls.len();
        self.command(
            cx,
            Some(format!("Opened {n} web page{} in browser.", plural(n))),
            |g| Ok(((), g.open_pages(urls))),
        );
    }

    fn close_tabs(&mut self, requests: Vec<CloseTabRequest>, cx: &mut Context<Self>) {
        self.command(cx, None, |g| Ok(((), g.close_tabs(requests))));
    }

    fn remove_pages(&mut self, pages: Vec<(String, String)>, cx: &mut Context<Self>) {
        let n = pages.len();
        self.command(
            cx,
            Some(format!("Removed {n} web page{}.", plural(n))),
            |g| Ok(((), g.remove_pages(&pages)?)),
        );
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let pages: Vec<(String, String)> = self
            .selection
            .iter()
            .filter_map(|s| Some((s.group_id.clone()?, s.url.clone())))
            .collect();
        if pages.is_empty() {
            return self.clear_selection(cx);
        }
        self.remove_pages(pages, cx);
    }

    fn copy_selected(&mut self, cx: &mut Context<Self>) {
        let urls = self.selected_urls();
        cx.write_to_clipboard(ClipboardItem::new_string(urls.join("\n")));
        let n = urls.len();
        self.show_message(format!("Copied {n} URL{}.", plural(n)), false, cx);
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
        self.command(cx, Some("Created a new group.".into()), |g| {
            Ok(((), g.create_group_from(&label, &selection)?.1))
        });
    }

    /// The legacy "add selected" (see [`Tablar::add_selection_to_group`]).
    fn add_selected_to(&mut self, group_id: String, cx: &mut Context<Self>) {
        let selection = self.selection_pairs();
        self.command(cx, Some("Added pages to the group.".into()), |g| {
            Ok(((), g.add_selection_to_group(&group_id, &selection)?))
        });
    }

    fn set_starred(&mut self, group_id: String, starred: bool, cx: &mut Context<Self>) {
        self.command(cx, None, |g| Ok(((), g.set_starred(&group_id, starred)?)));
    }

    fn remove_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.selection
            .retain(|s| s.group_id.as_deref() != Some(group_id.as_str()));
        self.command(cx, Some("Removed the group.".into()), |g| {
            Ok(((), g.remove_group(&group_id)?))
        });
    }

    fn edit_title(&mut self, group_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let label = self
            .model
            .read(cx)
            .tablar()
            .group(&group_id)
            .map(|g| g.label.clone())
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
            .is_none_or(|g| g.label == label);
        if !unchanged {
            self.command(cx, None, |g| Ok(((), g.set_label(&group_id, &label)?)));
        }
        cx.notify();
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    fn on_clear_selection(&mut self, _: &ClearSelection, _: &mut Window, cx: &mut Context<Self>) {
        self.clear_selection(cx);
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Which groups the shelf and history sections show.
fn visible_groups<'a>(
    g: &'a Tablar,
    query: &str,
    filter: Filter,
) -> (Vec<&'a Group>, Vec<&'a Group>) {
    let groups = if query.trim().is_empty() {
        g.groups()
    } else {
        g.search(query)
    };
    let shelf = groups
        .iter()
        .copied()
        .filter(|g| !g.is_structured())
        .collect();
    let mut history: Vec<&Group> = match filter {
        Filter::Modified | Filter::Used => groups
            .iter()
            .copied()
            .filter(|g| g.is_structured())
            .collect(),
        Filter::Starred => groups.iter().copied().filter(|g| g.is_starred).collect(),
    };
    if filter == Filter::Used {
        history.sort_by_key(|grp| std::cmp::Reverse(g.last_used(grp)));
    }
    (shelf, history)
}

// ---- rendering -------------------------------------------------------------
//
// Layout follows the legacy app: a grey browser band on top, then search,
// shelf and history; rows are one line high with title | URL columns, badges
// as dots that turn into labels (plus actions) on hover; the selection panel
// floats above everything.

/// A page row to render.
struct Row {
    id: String,
    group_id: Option<String>,
    url: String,
    title: String,
    /// Show the URL column (browser tabs show only the title).
    show_url: bool,
    /// Show the "open tab" badge and the open/close action.
    show_open: bool,
    border: bool,
    actions: Vec<AnyElement>,
}

impl Row {
    fn new(id: String, group_id: Option<&str>, url: &str, title: String) -> Self {
        Row {
            id,
            group_id: group_id.map(str::to_owned),
            url: url.to_owned(),
            title,
            show_url: true,
            show_open: true,
            border: true,
            actions: Vec::new(),
        }
    }
}

/// The puzzle icon the legacy app used for unstarred groups.
struct Puzzle;

impl IconNamed for Puzzle {
    fn path(self) -> SharedString {
        "icons/puzzle.svg".into()
    }
}

impl Render for TablarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.clone();
        let g = model.read(cx).tablar();
        let theme = cx.theme();
        let (shelf, history) = visible_groups(g, &self.query, self.filter);
        let searching = !self.query.trim().is_empty();
        let now = now_ms();

        let browser = self.render_browser(g, cx);
        let shelf_section = self.render_shelf(g, &shelf, searching, now, cx);
        let history_section = self.render_history(g, &history, searching, window, cx);
        let panel = self.render_panel(g, cx);
        let toast = self.render_toast(cx);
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
            .key_context("Tablar")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_clear_selection))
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
                    .track_scroll(&self.scroll)
                    .child(
                        v_flex().child(browser).child(
                            v_flex()
                                .px_5()
                                .pt_5()
                                // room to scroll the last group above the floating panel
                                .pb(if panel.is_some() { px(300.) } else { px(20.) })
                                .child(search)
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

    fn render_browser(&mut self, g: &Tablar, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let windows = g.open_windows();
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

        let body = if !g.is_connected() {
            div()
                .text_color(theme.muted_foreground)
                .child("Browser extension is not connected.")
                .into_any_element()
        } else if windows.is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .child("No open windows.")
                .into_any_element()
        } else if !self.browser_expanded {
            let now = now_ms();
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
                        .rounded(px(5.))
                        .bg(theme.background)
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
                list = list.child(self.render_window(g, ix, w, cx));
            }
            list.into_any_element()
        };

        v_flex()
            .gap_4()
            .px_5()
            .pt_6()
            .pb_5()
            .bg(theme.secondary)
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_window(
        &mut self,
        g: &Tablar,
        ix: usize,
        w: OpenWindow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let rows: Vec<AnyElement> = w
            .tabs
            .iter()
            .map(|tab| {
                let close = CloseTabRequest {
                    url: tab.url.clone(),
                    window_id: tab.window_id,
                    tab_id: tab.tab_id,
                    browser_name: Some(tab.browser_name.clone()),
                };
                let title = if tab.title.is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                };
                let id = format!("w{ix}-t{}", tab.tab_id.unwrap_or(0));
                let mut row = Row::new(id.clone(), None, &tab.url, title);
                // every row here is an open tab: no badge, just a way to close it
                row.show_url = false;
                row.show_open = false;
                row.actions.push(
                    action_button(format!("{id}-close"), "close tab", cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tabs(vec![close.clone()], cx);
                        }))
                        .into_any_element(),
                );
                self.render_row(g, row, cx)
            })
            .collect();

        let close_all: Vec<CloseTabRequest> = w
            .tabs
            .iter()
            .map(|t| CloseTabRequest {
                url: t.url.clone(),
                window_id: t.window_id,
                tab_id: t.tab_id,
                browser_name: Some(t.browser_name.clone()),
            })
            .collect();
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
                    .label("close window")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.close_tabs(close_all.clone(), cx)),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("select-window-{ix}")))
                    .small()
                    .label("select all")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select(select_all.clone(), cx)),
                    ),
            );

        let header = group_header(cx)
            .child(dot(OPEN, 12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_lg()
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
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(header)
            .children(rows)
            .child(buttons)
            .into_any_element()
    }

    fn render_shelf(
        &mut self,
        g: &Tablar,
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

        let mut body = v_flex().gap_1p5();
        if shelf.is_empty() {
            body = body.child(div().text_color(theme.muted_foreground).child(if searching {
                "No shelved pages match."
            } else {
                "No pages on the shelf. Use the browser extension's context menu to shelve pages."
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
                            .w_full()
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .my_1()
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
                    format!("shelf-{}-{url}", group.id),
                    Some(&group.id),
                    url,
                    g.title(url).to_owned(),
                );
                row.border = i + 1 < n;
                row.actions.push(
                    action_button(format!("shelf-{}-{url}-remove", group.id), "remove", cx)
                        .danger()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_pages(vec![(gid.clone(), page.clone())], cx);
                        }))
                        .into_any_element(),
                );
                rows.push(self.render_row(g, row, cx));
            }
            body = body.child(
                v_flex()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(black().opacity(0.2))
                    .overflow_hidden()
                    .children(rows),
            );
        }

        let list = div()
            .id("shelf-list")
            .when(!self.shelf_expanded, |d| {
                d.max_h(px(SHELF_HEIGHT)).overflow_y_scroll()
            })
            .child(body);

        v_flex()
            .gap_3()
            .pt_8()
            .pb_5()
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn render_history(
        &mut self,
        g: &Tablar,
        history: &[&Group],
        searching: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let filter_button =
            |id: &'static str, label: &'static str, filter: Filter, current: Filter| {
                let b = Button::new(id).xsmall().label(label).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.filter = filter;
                        this.history_limit = HISTORY_PAGE;
                        cx.notify();
                    },
                ));
                if filter == current {
                    b.primary()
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

        let mut body = v_flex().gap_8();
        if history.is_empty() {
            let text = if searching {
                "No curated groups match."
            } else if g.groups().is_empty() {
                "No curated groups yet. Select pages and group them to start."
            } else {
                "No curated groups found."
            };
            body = body.child(div().text_color(theme.muted_foreground).child(text));
        }
        for group in history.iter().take(self.history_limit) {
            body = body.child(self.render_group(g, group, window, cx));
        }
        if history.len() > self.history_limit {
            let hidden = history.len() - self.history_limit;
            body = body.child(
                Button::new("history-more")
                    .small()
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
        g: &Tablar,
        group: &Group,
        _window: &mut Window,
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
                        d.text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(group.label.clone())
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_title(gid.clone(), window, cx)
                    }))
                    .into_any_element()
            };

        let icon = if group.is_starred {
            Icon::new(IconName::Star).text_color(rgb(SELECTED))
        } else {
            Icon::new(Puzzle).text_color(theme.muted_foreground)
        };
        let header = group_header(cx).child(icon).child(title).child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(date_string(group.ts_modified)),
        );

        let expanded = self.expanded_groups.contains(&id);
        let shown = if expanded { n } else { ROW_LIMIT.min(n) };
        let rows: Vec<AnyElement> = group
            .pages
            .iter()
            .take(shown)
            .map(|url| {
                let row = Row::new(
                    format!("g-{id}-{url}"),
                    Some(&id),
                    url,
                    g.title(url).to_owned(),
                );
                self.render_row(g, row, cx)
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

        let mut buttons: Vec<AnyElement> = Vec::new();
        if !self.selection.is_empty() {
            let gid = id.clone();
            buttons.push(
                Button::new(SharedString::from(format!("add-{id}")))
                    .small()
                    .warning()
                    .label("add selected")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.add_selected_to(gid.clone(), cx)),
                    )
                    .into_any_element(),
            );
        }
        let urls = group.pages.clone();
        buttons.push(
            Button::new(SharedString::from(format!("open-{id}")))
                .small()
                .label(format!("open tab{}", plural(n)))
                .on_click(cx.listener(move |this, _, _, cx| this.open_pages(urls.clone(), cx)))
                .into_any_element(),
        );
        let gid = id.clone();
        buttons.push(
            Button::new(SharedString::from(format!("remove-group-{id}")))
                .small()
                .danger()
                .label("remove group")
                .on_click(cx.listener(move |this, _, _, cx| this.remove_group(gid.clone(), cx)))
                .into_any_element(),
        );
        let gid = id.clone();
        let starred = group.is_starred;
        buttons.push(
            Button::new(SharedString::from(format!("star-{id}")))
                .small()
                .label(if starred {
                    "unstar group"
                } else {
                    "star group"
                })
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set_starred(gid.clone(), !starred, cx)),
                )
                .into_any_element(),
        );
        let select: Vec<Selected> = group
            .pages
            .iter()
            .map(|u| Selected {
                group_id: Some(id.clone()),
                url: u.clone(),
            })
            .collect();
        buttons.push(
            Button::new(SharedString::from(format!("select-{id}")))
                .small()
                .label(if n > 1 { "select all" } else { "select" })
                .on_click(cx.listener(move |this, _, _, cx| this.select(select.clone(), cx)))
                .into_any_element(),
        );
        if group.pages.iter().any(|u| g.is_open(u)) {
            let requests: Vec<CloseTabRequest> = group
                .pages
                .iter()
                .map(|u| CloseTabRequest {
                    url: u.clone(),
                    ..Default::default()
                })
                .collect();
            buttons.push(
                Button::new(SharedString::from(format!("close-{id}")))
                    .small()
                    .success()
                    .label(format!("close open tab{}", plural(n)))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.close_tabs(requests.clone(), cx)),
                    )
                    .into_any_element(),
            );
        }

        v_flex()
            .child(header)
            .children(rows)
            .children(toggle_rows)
            .child(h_flex().gap_2p5().pt_2p5().flex_wrap().children(buttons))
            .into_any_element()
    }

    /// A one-line page row: favicon | title | URL. Badges are dots that turn
    /// into labels on hover, next to the row's actions. Clicking toggles selection.
    fn render_row(&mut self, g: &Tablar, mut row: Row, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = self.is_selected(row.group_id.as_deref(), &row.url);
        let open = row.show_open && g.is_open(&row.url);
        let muted = theme.muted_foreground;
        let globe = move || {
            Icon::new(IconName::Globe)
                .small()
                .text_color(muted)
                .into_any_element()
        };
        let icon: AnyElement = match g.favicon(&row.url).and_then(|f| self.favicons.get(&f)) {
            // some favicons are valid for browsers but not for gpui's decoder
            Some(image) => img(image)
                .size_4()
                .flex_none()
                .with_fallback(globe)
                .into_any_element(),
            None => globe(),
        };

        if row.show_open {
            let page = row.url.clone();
            let action = if open {
                action_button(format!("{}-close", row.id), "close tab", cx)
                    .success()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_tabs(
                            vec![CloseTabRequest {
                                url: page.clone(),
                                ..Default::default()
                            }],
                            cx,
                        );
                    }))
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
            badges.push(("open tab", OPEN));
        }

        let hover_group = SharedString::from(format!("row-{}", row.id));
        let gid = row.group_id.clone();
        let page = row.url.clone();
        let cell = |text: String| div().flex_1().min_w_0().px(px(5.)).truncate().child(text);

        div()
            .id(SharedString::from(row.id))
            .group(hover_group.clone())
            .relative()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .when(row.border, |r| r.border_b_1().border_color(theme.border))
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(gid.clone(), page.clone(), cx)))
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
                    .child(
                        cell(row.title)
                            .when(row.show_url, |c| c.border_r_1().border_color(theme.border)),
                    )
                    .when(row.show_url, |r| {
                        r.child(
                            cell(urls::without_protocol(&row.url).to_owned())
                                .text_color(theme.muted_foreground),
                        )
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
                    .bg(theme.background)
                    .opacity(0.)
                    .group_hover(hover_group, |s| s.opacity(1.))
                    .child(
                        h_flex()
                            .h_full()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .bg(theme.list_hover)
                            .children(badges.iter().map(|(text, color)| badge(text, *color)))
                            .children(row.actions),
                    ),
            )
            .into_any_element()
    }

    /// The selection floats above the lists, like the legacy app's panel.
    fn render_panel(&mut self, g: &Tablar, cx: &Context<Self>) -> Option<AnyElement> {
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

        let count = self.selection.len();
        let rows: Vec<AnyElement> = self
            .selection
            .clone()
            .into_iter()
            .rev()
            .enumerate()
            .map(|(i, s)| {
                let title = g.title(&s.url).to_owned();
                let id = format!("sel-{}-{}", s.group_id.as_deref().unwrap_or("-"), s.url);
                let mut row = Row::new(id, s.group_id.as_deref(), &s.url, title);
                row.border = i + 1 < count;
                self.render_row(g, row, cx)
            })
            .collect();
        let list = div()
            .id("selection-list")
            .max_h(px(5. * ROW_HEIGHT + 2.))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(v_flex().children(rows));

        let controls = match self.panel {
            Panel::List => {
                let urls = self.selected_urls();
                let many = urls.len() > 1;
                h_flex()
                    .gap_2p5()
                    .flex_wrap()
                    .child(
                        Button::new("panel-group")
                            .small()
                            .primary()
                            .icon(IconName::Plus)
                            .label("group")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_new_group(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("panel-open")
                            .small()
                            .label(if many { "open tabs" } else { "open tab" })
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.open_pages(urls.clone(), cx)
                                }),
                            ),
                    )
                    .child(
                        Button::new("panel-copy")
                            .small()
                            .icon(IconName::Copy)
                            .label(if many { "copy URLs" } else { "copy URL" })
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selected(cx))),
                    )
                    .when(self.selection.iter().any(|s| s.group_id.is_some()), |h| {
                        h.child(
                            Button::new("panel-remove")
                                .small()
                                .danger()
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
                                    .primary()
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
            .border_color(rgba((SELECTED << 8) | 0x99))
            .bg(theme.popover)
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
                .justify_center()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(black().opacity(0.), 0.),
                    linear_color_stop(black().opacity(0.75), 0.35),
                ))
                .child(card)
                .into_any_element(),
        )
    }

    fn render_toast(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (text, is_error) = self.message.as_ref()?;
        let theme = cx.theme();
        Some(
            div()
                .absolute()
                .left_5()
                .bottom_5()
                .max_w(px(500.))
                .px_4()
                .py_2p5()
                .rounded_lg()
                .shadow_lg()
                .bg(if *is_error { theme.danger } else { theme.info })
                .text_color(white())
                .font_weight(FontWeight::MEDIUM)
                .child(text.clone())
                .into_any_element(),
        )
    }
}

fn section_title(text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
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
fn action_button(id: String, label: &'static str, _cx: &Context<TablarView>) -> Button {
    Button::new(SharedString::from(id)).xsmall().label(label)
}

fn dot(color: u32, size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(rgb(color))
}

fn badge(text: &'static str, color: u32) -> impl IntoElement {
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(black())
        .bg(rgb(color))
        .child(text)
}

fn kbd(text: &'static str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}
