use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result};
use log::{debug, warn};

use crate::browser::{BrowserState, OpenTab, OpenWindow, VisitChange};
use crate::config::Config;
use crate::model::{Favicon, Group, Millis, PageMeta, now_ms};
use crate::protocol::{Inbound, Outbound, TabRef};
use crate::search;
use crate::server::{ClientId, Target};
use crate::shelf::Shelf;
use crate::store::Store;
use crate::undo::{GroupChange, UndoStack};
use crate::urls;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaviconRequest {
    pub host: String,
    pub favicon_url: String,
}

/// Side effects the caller must carry out after a state change.
#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    pub send: Vec<(Target, Outbound)>,
    pub fetch_favicons: Vec<FaviconRequest>,
    /// The user asked (via the extension's context menu) to curate these
    /// pages: bring the window up and pre-select them.
    pub select_pages: Vec<String>,
}

impl Effects {
    fn send(mut self, target: Target, msg: Outbound) -> Self {
        self.send.push((target, msg));
        self
    }
}

/// The application model: shelf, page metadata, browser state.
pub struct Tablar {
    store: Store,
    config: Config,
    shelf: Shelf,
    pages: HashMap<String, PageMeta>,
    browser: BrowserState,
    /// url -> search queries that led to it (in memory only)
    queries: HashMap<String, Vec<String>>,
    /// visit starts of pages currently being looked at
    open_visits: HashMap<String, Millis>,
    /// (browser, tab) -> searches at the start of the links that the tab followed
    trails: HashMap<(ClientId, i64), Vec<String>>,
    favicons: RefCell<HashMap<String, Option<Arc<Favicon>>>>,
    favicons_in_flight: HashSet<String>,
    undo: UndoStack,
    recording: Option<Recording>,
}

/// The command that is running, for undo.
struct Recording {
    what: &'static str,
    /// the groups that it touched, as they were before
    touched: Vec<(String, Option<Group>)>,
}

impl Tablar {
    pub fn open(store: Store, config: Config) -> Result<Self> {
        let shelf = Shelf::new(store.load_groups().context("loading groups")?);
        let pages = store
            .load_pages()
            .context("loading pages")?
            .into_iter()
            .collect();
        Ok(Tablar {
            store,
            config,
            shelf,
            pages,
            browser: BrowserState::default(),
            queries: HashMap::new(),
            open_visits: HashMap::new(),
            trails: HashMap::new(),
            favicons: RefCell::default(),
            favicons_in_flight: HashSet::new(),
            undo: UndoStack::default(),
            recording: None,
        })
    }

    // ---- reads ---------------------------------------------------------

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.shelf.get(id)
    }

    /// All groups, most recently modified first.
    pub fn groups(&self) -> Vec<&Group> {
        self.shelf.sorted()
    }

    pub fn search(&self, query: &str) -> Vec<&Group> {
        search::search(query, &self.shelf, |url| {
            self.pages.get(url).map(|p| p.title.as_str())
        })
    }

    /// Best known title: stored title, else the title of an open tab, else the URL.
    pub fn title<'a>(&'a self, url: &'a str) -> &'a str {
        match self.pages.get(url) {
            Some(p) if !p.title.is_empty() && p.title != url => &p.title,
            _ => self.browser.tab_title(url).unwrap_or(url),
        }
    }

    pub fn last_visit(&self, url: &str) -> Option<Millis> {
        self.pages.get(url).and_then(|p| p.last_visit)
    }

    /// Most recent visit of any page in the group (falls back to the modification time).
    pub fn last_used(&self, group: &Group) -> Millis {
        group
            .pages
            .iter()
            .filter_map(|u| self.last_visit(u))
            .max()
            .unwrap_or(group.ts_modified)
    }

    pub fn favicon(&self, url: &str) -> Option<Arc<Favicon>> {
        let host = urls::host(url)?;
        let mut cache = self.favicons.borrow_mut();
        if let Some(cached) = cache.get(&host) {
            return cached.clone();
        }
        let loaded = match self.store.load_favicon(&host) {
            Ok(f) => f.map(Arc::new),
            Err(e) => {
                warn!("[tablar] loading favicon for {host}: {e}");
                None
            }
        };
        cache.insert(host, loaded.clone());
        loaded
    }

    pub fn is_connected(&self) -> bool {
        self.browser.is_connected()
    }

    pub fn is_open(&self, url: &str) -> bool {
        self.browser.is_open(url)
    }

    pub fn is_shelved(&self, url: &str) -> bool {
        self.shelf.groups_for_url(url).any(|g| !g.is_structured())
    }

    pub fn open_windows(&self) -> Vec<OpenWindow> {
        self.browser.windows()
    }

    /// Suggests a group label: the latest search query that led to one of the pages.
    pub fn propose_label(&self, urls: &[String]) -> String {
        urls.iter()
            .find_map(|u| self.queries.get(u).and_then(|q| q.last()))
            .cloned()
            .unwrap_or_default()
    }

    // ---- shelf commands ------------------------------------------------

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

    // ---- undo ----------------------------------------------------------

    /// Starts a change, unless the command is a part of another one.
    fn record(&mut self, what: &'static str) {
        self.recording.get_or_insert(Recording {
            what,
            touched: Vec::new(),
        });
    }

    /// Makes everything since the last call one step for [`Self::undo`]. Call it after
    /// each command, also if it failed, because it may have changed something by then.
    pub fn finish_change(&mut self) {
        let Some(Recording { what, touched }) = self.recording.take() else {
            return;
        };
        let groups: Vec<GroupChange> = touched
            .into_iter()
            .map(|(id, before)| GroupChange {
                after: self.shelf.get(&id).cloned(),
                id,
                before,
            })
            .filter(|change| change.before != change.after)
            .collect();
        if !groups.is_empty() {
            self.undo.push(what, groups);
        }
    }

    /// Identifies the change that `undo` would take back.
    pub fn last_change(&self) -> Option<u64> {
        self.undo.undo.last().map(|change| change.id)
    }

    pub fn can_redo(&self) -> bool {
        !self.undo.redo.is_empty()
    }

    /// Takes back the last change. Returns what it was, or `None` if there is none.
    pub fn undo(&mut self) -> Result<Option<&'static str>> {
        self.finish_change();
        let Some(change) = self.undo.undo.pop() else {
            return Ok(None);
        };
        let result = change
            .groups
            .iter()
            .try_for_each(|g| self.restore(&g.id, g.before.as_ref()));
        let what = change.what;
        // after an error the user can try again
        match result {
            Ok(()) => self.undo.redo.push(change),
            Err(_) => self.undo.undo.push(change),
        }
        result.map(|()| Some(what))
    }

    /// Repeats the last change that was taken back.
    pub fn redo(&mut self) -> Result<Option<&'static str>> {
        self.finish_change();
        let Some(change) = self.undo.redo.pop() else {
            return Ok(None);
        };
        let result = change
            .groups
            .iter()
            .try_for_each(|g| self.restore(&g.id, g.after.as_ref()));
        let what = change.what;
        match result {
            Ok(()) => self.undo.undo.push(change),
            Err(_) => self.undo.redo.push(change),
        }
        result.map(|()| Some(what))
    }

    fn restore(&mut self, id: &str, group: Option<&Group>) -> Result<()> {
        match group {
            Some(group) => self.save(group.clone()),
            None => self.delete(id),
        }
    }

    // ---- browser commands ----------------------------------------------

    /// Opens pages in the most recently used browser. Several pages of one labelled group
    /// go into a tab group of that name.
    pub fn open_pages(&self, urls: Vec<String>) -> Effects {
        let label = (urls.len() > 1)
            .then(|| self.shared_group(&urls))
            .flatten()
            .map(|g| g.label.clone());
        Effects::default().send(
            Target::LastUsed,
            Outbound::OpenTabs {
                urls,
                label,
                new_window: self.config.open_tabs_in_new_window,
            },
        )
    }

    /// The labelled group that has all the pages; if there are several, the one with the
    /// fewest other pages.
    fn shared_group(&self, urls: &[String]) -> Option<&Group> {
        self.groups()
            .into_iter()
            .filter(|g| !g.label.is_empty() && urls.iter().all(|u| g.pages.contains(u)))
            .min_by_key(|g| g.pages.len())
    }

    pub fn close_tabs(&self, tabs: Vec<OpenTab>) -> Effects {
        let mut by_client: BTreeMap<ClientId, Vec<TabRef>> = BTreeMap::new();
        for tab in tabs {
            by_client.entry(tab.client).or_default().push(TabRef {
                id: tab.tab_id,
                url: tab.url,
            });
        }
        by_client
            .into_iter()
            .fold(Effects::default(), |effects, (client, tabs)| {
                effects.send(Target::Client(client), Outbound::CloseTabs { tabs })
            })
    }

    /// Closes every tab, in any browser, that shows one of the pages.
    pub fn close_pages(&self, urls: &[String]) -> Effects {
        self.close_tabs(
            self.browser
                .windows()
                .into_iter()
                .flat_map(|w| w.tabs)
                .filter(|t| urls.contains(&t.url))
                .collect(),
        )
    }

    // ---- extension messages --------------------------------------------

    pub fn handle_message(&mut self, client: ClientId, msg: Inbound) -> Result<Effects> {
        let mut effects = Effects::default();
        match msg {
            Inbound::Browser { name, windows } => {
                let changes = self.browser.apply(client, name, windows, now_ms());
                self.apply_visits(changes)?;
                let browser = &self.browser;
                self.trails
                    .retain(|(c, tab), _| *c != client || browser.has_tab(client, *tab));
                effects.fetch_favicons = self.missing_favicons();
            }
            Inbound::Navigation {
                tab_id,
                opener_tab_id,
                url,
                follows_link,
            } => self.follow(client, tab_id, opener_tab_id, url, follows_link),
            Inbound::Select { urls } => effects.select_pages = urls,
            Inbound::Shelve { urls } => effects = self.shelve(urls)?,
            Inbound::Ping => {}
        }
        Ok(effects)
    }

    pub fn handle_disconnected(&mut self, client: ClientId) -> Result<()> {
        self.trails.retain(|(c, _), _| *c != client);
        let changes = self.browser.disconnect(client);
        self.apply_visits(changes)
    }

    pub fn favicon_fetched(&mut self, req: &FaviconRequest, result: Result<Favicon>) -> Result<()> {
        self.favicons_in_flight.remove(&req.host);
        match result {
            Ok(favicon) => {
                self.store.writer().save_favicon(&req.host, &favicon)?;
                self.favicons
                    .borrow_mut()
                    .insert(req.host.clone(), Some(Arc::new(favicon)));
            }
            Err(e) => {
                debug!("[tablar] favicon for {} failed: {e}", req.host);
                // remember the failure for this session so we don't retry on every event
                self.favicons
                    .borrow_mut()
                    .entry(req.host.clone())
                    .or_insert(None);
            }
        }
        Ok(())
    }

    /// Persists open visits; call on shutdown.
    pub fn shutdown(&mut self) -> Result<()> {
        let open: Vec<String> = self.open_visits.keys().cloned().collect();
        self.apply_visits(
            open.into_iter()
                .map(|url| VisitChange::Ended { url })
                .collect(),
        )
    }

    // ---- internals -----------------------------------------------------

    /// Remembers which searches led to a page, following links across tabs.
    fn follow(
        &mut self,
        client: ClientId,
        tab: i64,
        opener: Option<i64>,
        url: String,
        follows_link: bool,
    ) {
        let mut trail = Vec::new();
        if follows_link {
            trail = self
                .trails
                .get(&(client, tab))
                .or_else(|| self.trails.get(&(client, opener?)))
                .cloned()
                .unwrap_or_default();
        }
        if !trail.is_empty() {
            self.queries.insert(url.clone(), trail.clone());
        }
        if let Some(query) = urls::search_engine_query(&url)
            && trail.last() != Some(&query)
        {
            trail.push(query);
        }
        self.trails.insert((client, tab), trail);
    }

    /// Remembers a group as it is before the running command changes it.
    fn touch(&mut self, id: &str) {
        if let Some(Recording { touched, .. }) = &mut self.recording
            && !touched.iter().any(|(touched, _)| touched == id)
        {
            touched.push((id.to_owned(), self.shelf.get(id).cloned()));
        }
    }

    fn save(&mut self, group: Group) -> Result<()> {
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

    fn delete(&mut self, id: &str) -> Result<()> {
        self.touch(id);
        self.store.writer().delete_group(id)?;
        self.shelf.remove(id);
        Ok(())
    }

    fn apply_visits(&mut self, changes: Vec<VisitChange>) -> Result<()> {
        let now = now_ms();
        for change in changes {
            match change {
                VisitChange::Started { url, title } => {
                    let page = self.pages.entry(url.clone()).or_default();
                    page.last_visit = Some(now);
                    // titles are empty or the URL while a page is still loading
                    if !title.is_empty() && title != url && page.title != title {
                        page.title = title;
                        self.store.writer().save_page_title(&url, &page.title)?;
                    } else if page.title.is_empty() {
                        page.title = url.clone();
                        self.store.writer().save_page_title(&url, &url)?;
                    }
                    self.open_visits.insert(url, now);
                }
                VisitChange::Retitled { url, title } => {
                    if !title.is_empty() && title != url {
                        let page = self.pages.entry(url.clone()).or_default();
                        page.title = title;
                        self.store.writer().save_page_title(&url, &page.title)?;
                    }
                }
                VisitChange::Ended { url } => {
                    if let Some(start) = self.open_visits.remove(&url) {
                        self.store.writer().insert_visit(&url, start, Some(now))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Favicons announced by open tabs that we don't have (or that changed).
    fn missing_favicons(&mut self) -> Vec<FaviconRequest> {
        let mut requests = Vec::new();
        let tabs: Vec<(String, String)> = self
            .browser
            .tabs()
            .filter_map(|t| Some((t.url.clone(), t.fav_icon_url.clone()?)))
            .collect();
        for (url, favicon_url) in tabs {
            let Some(host) = urls::host(&url) else {
                continue;
            };
            if favicon_url.is_empty() || self.favicons_in_flight.contains(&host) {
                continue;
            }
            let known = match self.favicons.borrow().get(&host) {
                Some(Some(f)) => Some(f.favicon_url.clone()),
                // failed earlier this session
                Some(None) => continue,
                None => None,
            };
            let known = match known {
                Some(k) => Some(k),
                None => self.store.favicon_url(&host).ok().flatten(),
            };
            if known.as_deref() == Some(favicon_url.as_str()) {
                continue;
            }
            self.favicons_in_flight.insert(host.clone());
            requests.push(FaviconRequest { host, favicon_url });
        }
        requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::*;

    fn tablar() -> Tablar {
        Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap()
    }

    fn tab(id: i64, url: &str, active: bool) -> Tab {
        Tab {
            id,
            url: url.into(),
            title: format!("title of {url}"),
            active,
            fav_icon_url: Some(format!("{url}/favicon.ico")),
            ..Default::default()
        }
    }

    fn browser(focused: bool, tabs: Vec<Tab>) -> Inbound {
        Inbound::Browser {
            name: "Chrome".into(),
            windows: vec![Window {
                id: 1,
                focused,
                tabs,
            }],
        }
    }

    #[test]
    fn group_lifecycle_is_persisted() -> Result<()> {
        let mut tablar = tablar();
        let (id, _) = tablar.create_group(
            " research ",
            vec!["https://a.com".into(), "https://b.com".into()],
        )?;
        tablar.set_starred(&id, true)?;
        tablar.add_to_group(&id, vec!["https://c.com".into(), "https://a.com".into()])?;
        assert_eq!(tablar.group(&id).unwrap().label, "research");
        assert_eq!(tablar.group(&id).unwrap().pages.len(), 3);

        // reload from the same store
        let reloaded = Tablar::open(
            std::mem::replace(&mut tablar.store, Store::open_in_memory()?),
            Config::default(),
        )?;
        assert_eq!(reloaded.group(&id), tablar.group(&id));

        tablar.remove_pages(&[(id.clone(), "https://a.com".into())])?;
        assert_eq!(
            tablar.group(&id).unwrap().pages,
            vec!["https://b.com", "https://c.com"]
        );
        tablar.remove_pages(&[
            (id.clone(), "https://b.com".into()),
            (id.clone(), "https://c.com".into()),
        ])?;
        assert!(tablar.group(&id).is_none(), "empty groups are deleted");
        Ok(())
    }

    #[test]
    fn shelving_several_pages_keeps_their_order() -> Result<()> {
        let mut tablar = tablar();
        let urls: Vec<String> = (0..20).map(|i| format!("https://a.com/{i}")).collect();
        tablar.shelve(urls.clone())?;
        let shelved: Vec<&String> = tablar.groups().iter().map(|g| &g.pages[0]).collect();
        assert_eq!(shelved, urls.iter().collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn opening_a_group_passes_its_label() -> Result<()> {
        let mut tablar = tablar();
        let urls = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        tablar.create_group("everything", urls(&["a", "b", "c"]))?;
        tablar.create_group("trip", urls(&["a", "b"]))?;
        tablar.create_group("", urls(&["c", "d"]))?;
        let label = |list: &[&str]| match tablar.open_pages(urls(list)).send.remove(0).1 {
            Outbound::OpenTabs { label, .. } => label,
            other => panic!("{other:?}"),
        };
        assert_eq!(label(&["a", "b"]).as_deref(), Some("trip"));
        assert_eq!(label(&["b", "c"]).as_deref(), Some("everything"));
        assert_eq!(label(&["c", "d"]), None, "the group has no label");
        assert_eq!(label(&["a", "d"]), None, "not in the same group");
        assert_eq!(label(&["a"]), None, "a single page needs no tab group");
        Ok(())
    }

    #[test]
    fn closing_pages_finds_their_tabs_in_every_browser() -> Result<()> {
        let mut tablar = tablar();
        tablar.handle_message(
            1,
            browser(true, vec![tab(1, "a", true), tab(2, "b", false)]),
        )?;
        tablar.handle_message(
            2,
            browser(false, vec![tab(1, "c", true), tab(5, "a", false)]),
        )?;
        let close = |id, url: &str| Outbound::CloseTabs {
            tabs: vec![TabRef {
                id,
                url: url.into(),
            }],
        };
        assert_eq!(
            tablar.close_pages(&["a".into(), "not open".into()]).send,
            vec![
                (Target::Client(1), close(1, "a")),
                (Target::Client(2), close(5, "a"))
            ]
        );
        assert!(tablar.close_pages(&["not open".into()]).send.is_empty());
        Ok(())
    }

    #[test]
    fn extension_connect_tracks_tabs_visits_and_favicons() -> Result<()> {
        let mut tablar = tablar();
        let effects =
            tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
        assert!(effects.send.is_empty());
        assert_eq!(
            effects.fetch_favicons,
            vec![FaviconRequest {
                host: "a.com".into(),
                favicon_url: "https://a.com/favicon.ico".into()
            }]
        );
        assert!(tablar.is_open("https://a.com"));

        // no duplicate fetch while in flight
        let effects =
            tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
        assert!(effects.fetch_favicons.is_empty());
        assert_eq!(tablar.title("https://a.com"), "title of https://a.com");
        assert!(tablar.last_visit("https://a.com").is_some());

        let req = FaviconRequest {
            host: "a.com".into(),
            favicon_url: "https://a.com/favicon.ico".into(),
        };
        tablar.favicon_fetched(
            &req,
            Ok(Favicon {
                favicon_url: req.favicon_url.clone(),
                content_type: "image/png".into(),
                data: vec![1],
            }),
        )?;
        assert!(tablar.favicon("https://a.com/page").is_some());

        tablar.handle_disconnected(1)?;
        assert!(!tablar.is_connected());
        assert!(tablar.store().load_pages()?[0].1.last_visit.is_some());
        Ok(())
    }

    #[test]
    fn shelving_and_selecting_pages() -> Result<()> {
        let mut tablar = tablar();
        let urls = vec!["u".to_string()];
        tablar.handle_message(1, Inbound::Shelve { urls: urls.clone() })?;
        tablar.handle_message(1, Inbound::Shelve { urls: urls.clone() })?;
        assert_eq!(tablar.groups().len(), 1, "same page is not shelved twice");

        let effects = tablar.handle_message(1, Inbound::Select { urls })?;
        assert_eq!(effects.select_pages, vec!["u"]);
        Ok(())
    }

    #[test]
    fn grouping_a_selection_moves_shelved_pages_and_copies_the_rest() -> Result<()> {
        let mut tablar = tablar();
        let (shelved, _) = tablar.create_group("", vec!["s".into()])?;
        let (structured, _) = tablar.create_group("keep", vec!["k1".into(), "k2".into()])?;
        // an open tab that was never focused: its title comes from the tab
        tablar.handle_message(1, browser(false, vec![tab(1, "t", false)]))?;
        assert_eq!(tablar.title("t"), "title of t");

        let selection = vec![
            (Some(shelved.clone()), "s".to_string()),
            (Some(structured.clone()), "k1".to_string()),
            (None, "t".to_string()),
            (None, "s".to_string()),
        ];
        let (id, _) = tablar.create_group_from("new", &selection)?;
        assert_eq!(tablar.group(&id).unwrap().pages, vec!["s", "k1", "t"]);
        assert!(tablar.group(&shelved).is_none(), "the shelved page moved");
        assert_eq!(
            tablar.group(&structured).unwrap().pages.len(),
            2,
            "structured groups keep their pages"
        );
        assert!(
            tablar
                .store()
                .load_pages()?
                .iter()
                .any(|(u, p)| u == "t" && p.title == "title of t")
        );

        let (other, _) = tablar.create_group("", vec!["o".into()])?;
        tablar.add_selection_to_group(
            &structured,
            &[
                (Some(other.clone()), "o".into()),
                (Some(structured.clone()), "k1".into()),
            ],
        )?;
        assert_eq!(
            tablar.group(&structured).unwrap().pages,
            vec!["k1", "k2", "o"]
        );
        assert!(tablar.group(&other).is_none());
        Ok(())
    }

    #[test]
    fn moves_pages_within_and_between_groups() -> Result<()> {
        let mut tablar = tablar();
        let urls = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let (a, _) = tablar.create_group("a", urls("1 2 3"))?;
        let (b, _) = tablar.create_group("b", urls("4"))?;
        let modified = tablar.group(&a).unwrap().ts_modified;

        tablar.move_page(Some(&a), "3", &a, Some("1"))?;
        assert_eq!(tablar.group(&a).unwrap().pages, urls("3 1 2"));
        tablar.move_page(Some(&a), "3", &a, None)?;
        tablar.move_page(Some(&a), "1", &a, Some("1"))?;
        assert_eq!(tablar.group(&a).unwrap().pages, urls("1 2 3"));
        assert_eq!(tablar.group(&a).unwrap().ts_modified, modified);

        tablar.move_page(Some(&a), "2", &b, Some("4"))?;
        assert_eq!(tablar.group(&a).unwrap().pages, urls("1 3"));
        assert_eq!(tablar.group(&b).unwrap().pages, urls("2 4"));

        // an open tab is copied, and the last page takes its group with it
        tablar.move_page(None, "5", &a, None)?;
        tablar.move_page(Some(&b), "4", &a, None)?;
        tablar.move_page(Some(&b), "2", &a, None)?;
        assert_eq!(tablar.group(&a).unwrap().pages, urls("1 3 5 4 2"));
        assert!(tablar.group(&b).is_none());
        assert_eq!(tablar.store().load_groups()?.len(), 1);
        Ok(())
    }

    #[test]
    fn every_change_can_be_undone_and_redone() -> Result<()> {
        type Command<'a> = (&'a str, Box<dyn Fn(&mut Tablar) -> Result<Effects> + 'a>);
        let mut tablar = tablar();
        let (a, _) = tablar.create_group("a", vec!["1".into(), "2".into(), "3".into()])?;
        let (b, _) = tablar.create_group("b", vec!["4".into()])?;
        let (shelved, _) = tablar.create_group("", vec!["s".into()])?;
        tablar.finish_change();
        let selection = [(Some(shelved), "s".to_owned()), (None, "tab".to_owned())];

        // in this order: each command works on what the ones before it left
        let commands: Vec<Command> = vec![
            (
                "shelve",
                Box::new(|t| t.shelve(vec!["x".into(), "y".into()])),
            ),
            ("rename group", Box::new(|t| t.set_label(&a, "new"))),
            ("star group", Box::new(|t| t.set_starred(&a, true))),
            ("unstar group", Box::new(|t| t.set_starred(&a, false))),
            (
                "move page",
                Box::new(|t| t.move_page(Some(&a), "3", &a, Some("1"))),
            ),
            (
                "move page",
                Box::new(|t| t.move_page(Some(&b), "4", &a, None)),
            ),
            (
                "new group",
                Box::new(|t| Ok(t.create_group_from("c", &selection)?.1)),
            ),
            (
                "add pages",
                Box::new(|t| t.add_selection_to_group(&a, &selection)),
            ),
            (
                "remove pages",
                Box::new(|t| t.remove_pages(&[(a.clone(), "1".into())])),
            ),
            ("remove group", Box::new(|t| t.remove_group(&a))),
        ];
        let state = |t: &Tablar| -> Result<Vec<Group>> {
            let groups: Vec<Group> = t.groups().into_iter().cloned().collect();
            let mut stored = t.store().load_groups()?;
            stored.sort_by(|a, b| (b.ts_modified, &a.id).cmp(&(a.ts_modified, &b.id)));
            assert_eq!(groups, stored, "the database has the same");
            Ok(groups)
        };
        let mut states = vec![state(&tablar)?];
        for (_, command) in &commands {
            command(&mut tablar)?;
            tablar.finish_change();
            states.push(state(&tablar)?);
        }
        for (i, (what, _)) in commands.iter().enumerate().rev() {
            assert_eq!(tablar.undo()?, Some(*what));
            assert_eq!(state(&tablar)?, states[i], "undo {what}");
        }
        for (i, (what, _)) in commands.iter().enumerate() {
            assert_eq!(tablar.redo()?, Some(*what));
            assert_eq!(state(&tablar)?, states[i + 1], "redo {what}");
        }
        assert_eq!(tablar.redo()?, None);

        // a new change ends redoing, a command without effect does not
        tablar.undo()?;
        tablar.shelve(vec!["x".into()])?;
        assert_eq!(tablar.redo()?, Some("remove group"));
        tablar.undo()?;
        tablar.shelve(vec!["z".into()])?;
        assert_eq!(tablar.redo()?, None);
        Ok(())
    }

    #[test]
    fn searches_propose_labels() -> Result<()> {
        let mut tablar = tablar();
        let mut go = |tab_id, opener_tab_id, url: &str, follows_link| {
            tablar.handle_message(
                1,
                Inbound::Navigation {
                    tab_id,
                    opener_tab_id,
                    url: url.into(),
                    follows_link,
                },
            )
        };
        go(
            1,
            None,
            "https://www.google.com/search?q=gpui+text+input",
            false,
        )?;
        go(1, None, "https://zed.dev/docs", true)?;
        // a link opened in a new tab continues the trail, a typed address does not
        go(2, Some(1), "https://zed.dev/blog", true)?;
        go(1, None, "https://example.com", false)?;
        go(1, None, "https://example.com/next", true)?;

        for url in ["https://zed.dev/docs", "https://zed.dev/blog"] {
            assert_eq!(tablar.propose_label(&[url.into()]), "gpui text input");
        }
        for url in ["https://example.com", "https://example.com/next"] {
            assert_eq!(tablar.propose_label(&[url.into()]), "");
        }
        Ok(())
    }

    #[test]
    fn a_title_that_arrives_late_is_saved() -> Result<()> {
        let mut tablar = tablar();
        let mut loading = tab(1, "https://a.com", true);
        loading.title = String::new();
        tablar.handle_message(1, browser(true, vec![loading]))?;
        tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
        assert_eq!(
            tablar.store().load_pages()?[0].1.title,
            "title of https://a.com"
        );
        Ok(())
    }
}
