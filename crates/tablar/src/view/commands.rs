//! What the user can do: runs the commands of the model and reports what happened.

use std::time::Duration;

use gpui_kit::*;
use tablar_core::browser::{ConnectedBrowser, OpenTab};
use tablar_core::{Effects, Tablar};

use super::selection::Selected;
use super::style::plural;
use super::{Panel, TablarView};

pub(super) struct Message {
    pub(super) text: SharedString,
    pub(super) is_error: bool,
    /// The change it reports. It has an undo button while that is the last change.
    pub(super) change: Option<u64>,
}

impl TablarView {
    pub(super) fn show_message(
        &mut self,
        text: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.show(text.into(), is_error, None, cx);
    }

    pub(super) fn show(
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
    pub(super) fn command<R>(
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

    pub(super) fn undo(&mut self, cx: &mut Context<Self>) {
        let undone = self.command(cx, None, |tablar| Ok((tablar.undo()?, Effects::default())));
        self.after_undo(undone.flatten(), "Undid", cx);
    }

    pub(super) fn redo(&mut self, cx: &mut Context<Self>) {
        let redone = self.command(cx, None, |tablar| Ok((tablar.redo()?, Effects::default())));
        self.after_undo(redone.flatten(), "Redid", cx);
    }

    pub(super) fn after_undo(
        &mut self,
        what: Option<&'static str>,
        done: &str,
        cx: &mut Context<Self>,
    ) {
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

    /// Without a browser, the pages open in the default one, or if that is not connected, in
    /// the one used last.
    pub(super) fn open_pages(
        &mut self,
        urls: Vec<String>,
        browser: Option<&ConnectedBrowser>,
        cx: &mut Context<Self>,
    ) {
        let n = urls.len();
        let usual = self.default_browser(&self.model.read(cx).tablar().browsers());
        let browser = browser.or(usual.as_ref());
        let place = browser.map_or("browser", |b| &b.name);
        self.command(
            cx,
            Some(format!("Opened {n} web page{} in {place}.", plural(n))),
            |tablar| Ok(((), tablar.open_pages(urls, browser.map(|b| b.client)))),
        );
    }

    pub(super) fn open_selected(
        &mut self,
        browser: Option<&ConnectedBrowser>,
        cx: &mut Context<Self>,
    ) {
        self.open_pages(self.selected_urls(), browser, cx);
        self.clear_selection(cx);
    }

    /// Reopens tabs of the list in another browser (see [`Tablar::move_tabs`]).
    pub(super) fn move_tabs(
        &mut self,
        mut tabs: Vec<OpenTab>,
        label: Option<String>,
        to: Option<&ConnectedBrowser>,
        cx: &mut Context<Self>,
    ) {
        let Some(to) = to else {
            return;
        };
        // the list starts with the last one
        tabs.reverse();
        let n = tabs.len();
        let message = format!("Moving {n} tab{} to {}…", plural(n), to.name);
        self.command(cx, Some(message), |tablar| {
            Ok(((), tablar.move_tabs(tabs, label, to.client)))
        });
    }

    pub(super) fn shelve(&mut self, url: String, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.shelve(vec![url])?)));
    }

    pub(super) fn shelve_all(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let n = urls.len();
        let message = format!("Shelved {n} web page{}.", plural(n));
        self.command(cx, Some(message), |tablar| Ok(((), tablar.shelve(urls)?)));
    }

    pub(super) fn show_tab(&mut self, tab: &OpenTab, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.show_tab(tab))));
    }

    pub(super) fn close_tabs(&mut self, tabs: Vec<OpenTab>, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.close_tabs(tabs))));
    }

    pub(super) fn close_pages(&mut self, urls: &[String], cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| Ok(((), tablar.close_pages(urls))));
    }

    pub(super) fn remove_pages(&mut self, pages: Vec<(String, String)>, cx: &mut Context<Self>) {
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

    pub(super) fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let pages: Vec<(String, String)> = self
            .selection
            .iter()
            .filter_map(|s| Some((s.group_id.clone()?, s.url.clone())))
            .collect();
        self.remove_pages(pages, cx);
        self.clear_selection(cx);
    }

    pub(super) fn copy_selected(&mut self, cx: &mut Context<Self>) {
        let urls = self.selected_urls();
        cx.write_to_clipboard(ClipboardItem::new_string(urls.join("\n")));
        let n = urls.len();
        self.show_message(format!("Copied {n} URL{}.", plural(n)), false, cx);
        self.clear_selection(cx);
    }

    pub(super) fn start_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn create_group(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn add_selected_to(&mut self, group_id: String, cx: &mut Context<Self>) {
        let selection = self.selection_pairs();
        let added = self.command(cx, Some("Added pages to the group.".into()), |tablar| {
            Ok(((), tablar.add_selection_to_group(&group_id, &selection)?))
        });
        if added.is_some() {
            self.clear_selection(cx);
        }
    }

    /// Puts a dragged page into a group, before another page or at the end.
    pub(super) fn drop_page(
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

    pub(super) fn set_starred(&mut self, group_id: String, starred: bool, cx: &mut Context<Self>) {
        self.command(cx, None, |tablar| {
            Ok(((), tablar.set_starred(&group_id, starred)?))
        });
    }

    pub(super) fn remove_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        let removed = self.command(cx, Some("Removed the group.".into()), |tablar| {
            Ok(((), tablar.remove_group(&group_id)?))
        });
        if removed.is_some() {
            self.selection
                .retain(|s| s.group_id.as_deref() != Some(group_id.as_str()));
        }
    }

    pub(super) fn edit_title(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn commit_title(&mut self, cx: &mut Context<Self>) {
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
}
