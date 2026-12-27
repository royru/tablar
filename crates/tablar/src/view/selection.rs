//! Which pages are selected, and the cursor that the keyboard moves through the rows.

use gpui_kit::*;
use tablar_core::{Group, Tablar, search};

use super::browser::{listed_windows, window_key};
use super::row::{group_row_id, shelf_row_id, tab_row_id};
use super::{Filter, Panel, ROW_LIMIT, TablarView};

/// A selected page. Browser tabs have no group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Selected {
    pub(super) group_id: Option<String>,
    pub(super) url: String,
}

/// A page row in the lists, as the keyboard and shift-clicks see it.
pub(super) struct RowRef {
    pub(super) id: String,
    pub(super) page: Selected,
}

impl TablarView {
    pub(super) fn toggle(&mut self, item: Selected, cx: &mut Context<Self>) {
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

    pub(super) fn select(
        &mut self,
        items: impl IntoIterator<Item = Selected>,
        cx: &mut Context<Self>,
    ) {
        for item in items {
            if !self.selection.contains(&item) {
                self.selection.push(item);
                self.selection_scroll.scroll_to_bottom();
            }
        }
        cx.notify();
    }

    pub(super) fn select_urls(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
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

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        self.panel = Panel::List;
        cx.notify();
    }

    pub(super) fn selected_urls(&self) -> Vec<String> {
        let mut urls: Vec<String> = Vec::new();
        for s in &self.selection {
            if !urls.contains(&s.url) {
                urls.push(s.url.clone());
            }
        }
        urls
    }

    pub(super) fn selection_pairs(&self) -> Vec<(Option<String>, String)> {
        self.selection
            .iter()
            .map(|s| (s.group_id.clone(), s.url.clone()))
            .collect()
    }

    /// Toggles a row, or with shift selects all rows since the last one.
    pub(super) fn click_row(
        &mut self,
        id: String,
        page: Selected,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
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

    /// All page rows on the screen or a scroll away, from top to bottom.
    pub(super) fn visible_rows(&self, tablar: &Tablar) -> Vec<RowRef> {
        let mut rows = Vec::new();
        for window in listed_windows(tablar) {
            if self.open_window != Some(window_key(&window)) {
                continue;
            }
            let sections = tablar.sections(window.tabs).into_iter();
            rows.extend(sections.flat_map(|(_, tabs)| tabs).map(|tab| RowRef {
                id: tab_row_id(&tab),
                page: Selected {
                    group_id: None,
                    url: tab.url,
                },
            }));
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
    pub(super) fn shown_pages(&self, tablar: &Tablar, group: &Group) -> Vec<String> {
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

    pub(super) fn is_cursor(&self, id: &str) -> bool {
        self.cursor_visible && self.cursor.as_deref() == Some(id)
    }

    pub(super) fn cursor_page(&self, cx: &App) -> Option<Selected> {
        self.visible_rows(self.model.read(cx).tablar())
            .into_iter()
            .find(|row| self.is_cursor(&row.id))
            .map(|row| row.page)
    }

    pub(super) fn move_cursor(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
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

    pub(super) fn show_cursor(&mut self, id: String, cx: &mut Context<Self>) {
        self.cursor = Some(id);
        self.cursor_visible = true;
        self.reveal.set(true);
        cx.notify();
    }
}

/// Which groups the shelf and history sections show.
pub(super) fn visible_groups<'a>(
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
