//! Commands that change groups and the shelf.

use anyhow::{Context, Result};

use super::{Effects, Tablar};
use crate::model::{Group, now_ms};

impl Tablar {
    /// Puts each page on the shelf, unless it is there already. The shelf shows the newest
    /// page first, so each page is a bit older than the one before it to keep their order.
    pub fn shelve(&mut self, urls: Vec<String>) -> Result<Effects> {
        self.record("shelve");
        let now = now_ms();
        for (age, url) in (0..).zip(urls) {
            if !self.is_shelved(&url) {
                let mut group = Group::new("", vec![url]);
                group.ts_saved = now - age;
                group.ts_modified = now - age;
                self.save(group)?;
            }
        }
        Ok(Effects::default())
    }

    pub fn create_group(&mut self, label: &str, urls: Vec<String>) -> Result<(String, Effects)> {
        self.record("new group");
        let group = Group::new(label.trim(), urls);
        let id = group.id.clone();
        self.save(group)?;
        Ok((id, Effects::default()))
    }

    /// Groups a selection of pages under a new label. Pages that were alone
    /// on the shelf move into the new group; pages that belong to structured
    /// groups (or to no group, like open tabs) are copied.
    pub fn create_group_from(
        &mut self,
        label: &str,
        selection: &[(Option<String>, String)],
    ) -> Result<(String, Effects)> {
        self.record("new group");
        let (urls, shelved) = self.split_selection(selection, None);
        let (id, _) = self.create_group(label, urls)?;
        self.remove_pages(&shelved)?;
        Ok((id, Effects::default()))
    }

    /// Adds a selection to an existing group, moving pages that were alone on the shelf.
    pub fn add_selection_to_group(
        &mut self,
        id: &str,
        selection: &[(Option<String>, String)],
    ) -> Result<Effects> {
        self.record("add pages");
        let (urls, shelved) = self.split_selection(selection, Some(id));
        self.add_to_group(id, urls)?;
        self.remove_pages(&shelved)?;
        Ok(Effects::default())
    }

    /// Unique URLs of a selection, plus the (group, url) pairs that sit alone on the shelf.
    fn split_selection(
        &self,
        selection: &[(Option<String>, String)],
        target: Option<&str>,
    ) -> (Vec<String>, Vec<(String, String)>) {
        let mut urls: Vec<String> = Vec::new();
        let mut shelved = Vec::new();
        for (group_id, url) in selection {
            if !urls.contains(url) {
                urls.push(url.clone());
            }
            if let Some(gid) = group_id
                && Some(gid.as_str()) != target
                && self.shelf.get(gid).is_some_and(|g| !g.is_structured())
            {
                shelved.push((gid.clone(), url.clone()));
            }
        }
        (urls, shelved)
    }

    /// Adds pages to an existing group (marks it as modified).
    pub fn add_to_group(&mut self, id: &str, urls: Vec<String>) -> Result<Effects> {
        self.record("add pages");
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        if group.add_pages(urls) > 0 {
            group.ts_modified = now_ms();
            self.save(group)?;
        }
        Ok(Effects::default())
    }

    /// Relabeling does not count as a modification.
    pub fn set_label(&mut self, id: &str, label: &str) -> Result<Effects> {
        self.record("rename group");
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        group.label = label.trim().to_owned();
        self.save(group)?;
        Ok(Effects::default())
    }

    pub fn set_starred(&mut self, id: &str, starred: bool) -> Result<Effects> {
        self.record(if starred {
            "star group"
        } else {
            "unstar group"
        });
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        group.is_starred = starred;
        self.save(group)?;
        Ok(Effects::default())
    }

    /// Removes pages from groups; groups that become empty are deleted.
    pub fn remove_pages(&mut self, pages: &[(String, String)]) -> Result<Effects> {
        self.record("remove pages");
        for (group_id, url) in pages {
            let Some(mut group) = self.shelf.get(group_id).cloned() else {
                continue;
            };
            group.pages.retain(|u| u != url);
            if group.pages.is_empty() {
                self.delete(group_id)?;
            } else {
                self.save(group)?;
            }
        }
        Ok(Effects::default())
    }

    /// Puts a page into a group before another page, or at the end. It leaves the group
    /// that it comes from, if any. Reordering a group does not count as a modification.
    pub fn move_page(
        &mut self,
        from: Option<&str>,
        url: &str,
        to: &str,
        before: Option<&str>,
    ) -> Result<Effects> {
        self.record("move page");
        if before == Some(url) {
            return Ok(Effects::default());
        }
        let mut group = self.shelf.get(to).cloned().context("group not found")?;
        group.pages.retain(|u| u != url);
        let at = before
            .and_then(|before| group.pages.iter().position(|u| u == before))
            .unwrap_or(group.pages.len());
        group.pages.insert(at, url.to_owned());
        if from != Some(to) {
            group.ts_modified = now_ms();
        }
        self.save(group)?;
        if let Some(from) = from.filter(|from| *from != to) {
            self.remove_pages(&[(from.to_owned(), url.to_owned())])?;
        }
        Ok(Effects::default())
    }

    pub fn remove_group(&mut self, id: &str) -> Result<Effects> {
        self.record("remove group");
        self.delete(id)?;
        Ok(Effects::default())
    }

    pub(super) fn save(&mut self, group: Group) -> Result<()> {
        self.touch(&group.id);
        // remember titles of pages curated straight from open tabs, which may never have been focused
        for url in &group.pages {
            let known = self
                .pages
                .get(url)
                .is_some_and(|p| !p.title.is_empty() && p.title != *url);
            if !known && let Some(title) = self.browser.tab_title(url).map(str::to_owned) {
                self.store.writer().save_page_title(url, &title)?;
                self.pages.entry(url.clone()).or_default().title = title;
            }
        }
        self.store.writer().save_group(&group)?;
        self.shelf.upsert(group);
        Ok(())
    }

    pub(super) fn delete(&mut self, id: &str) -> Result<()> {
        self.touch(id);
        self.store.writer().delete_group(id)?;
        self.shelf.remove(id);
        Ok(())
    }
}
