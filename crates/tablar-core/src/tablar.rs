use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result};
use log::{debug, warn};

use crate::browser::{BrowserState, OpenWindow, VisitChange};
use crate::config::Config;
use crate::model::{Favicon, Group, Millis, PageMeta, now_ms};
use crate::protocol::{
    CloseTabRequest, ConfigRequest, CurationLocation, Inbound, OpenTabsRequest, Outbound,
};
use crate::search;
use crate::server::{ClientId, Target};
use crate::shelf::Shelf;
use crate::store::Store;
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
    /// url -> search queries that led to it (in memory only, as before)
    queries: HashMap<String, Vec<String>>,
    /// visit starts of pages currently being looked at
    open_visits: HashMap<String, Millis>,
    /// client -> extension installation id
    clients: HashMap<ClientId, String>,
    favicons: RefCell<HashMap<String, Option<Arc<Favicon>>>>,
    favicons_in_flight: HashSet<String>,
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
            clients: HashMap::new(),
            favicons: RefCell::default(),
            favicons_in_flight: HashSet::new(),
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

    pub fn create_group(&mut self, label: &str, urls: Vec<String>) -> Result<(String, Effects)> {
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
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        if group.add_pages(urls) > 0 {
            group.ts_modified = now_ms();
            self.save(group)?;
        }
        Ok(Effects::default())
    }

    /// Relabeling does not count as a modification.
    pub fn set_label(&mut self, id: &str, label: &str) -> Result<Effects> {
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        group.label = label.trim().to_owned();
        self.save(group)?;
        Ok(Effects::default())
    }

    pub fn set_starred(&mut self, id: &str, starred: bool) -> Result<Effects> {
        let mut group = self.shelf.get(id).cloned().context("group not found")?;
        group.is_starred = starred;
        self.save(group)?;
        Ok(Effects::default())
    }

    /// Removes pages from groups; groups that become empty are deleted.
    pub fn remove_pages(&mut self, pages: &[(String, String)]) -> Result<Effects> {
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

    pub fn remove_group(&mut self, id: &str) -> Result<Effects> {
        self.delete(id)?;
        Ok(Effects::default())
    }

    // ---- browser commands ----------------------------------------------

    /// Opens pages in the most recently used browser. If they all belong to
    /// one group, its label is passed along (Chrome turns it into a tab group).
    pub fn open_pages(&self, urls: Vec<String>) -> Effects {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for url in &urls {
            for g in self.shelf.groups_for_url(url) {
                *counts.entry(g.id.as_str()).or_default() += 1;
            }
        }
        let label = counts
            .into_iter()
            .filter(|(_, n)| *n == urls.len())
            .filter_map(|(id, _)| self.shelf.get(id))
            .map(|g| g.label.clone())
            .find(|l| !l.is_empty());
        Effects::default().send(
            Target::LastUsed,
            Outbound::OpenTabs(OpenTabsRequest { urls, label }),
        )
    }

    pub fn close_tabs(&self, requests: Vec<CloseTabRequest>) -> Effects {
        Effects::default().send(Target::All, Outbound::CloseTabs(requests))
    }

    // ---- extension messages --------------------------------------------

    pub fn handle_message(&mut self, client: ClientId, msg: Inbound) -> Result<Effects> {
        let mut effects = Effects::default();
        match msg {
            Inbound::Event(event) => {
                self.clients
                    .insert(client, event.runtime_info.installation_id.clone());
                let changes = self.browser.apply(&event);
                self.apply_visits(changes)?;
                effects.fetch_favicons = self.missing_favicons();
                if event.kind == crate::protocol::BrowserEventType::WsConnected {
                    effects.send.push((
                        Target::Client(client),
                        Outbound::Config(ConfigRequest {
                            app_mode: "gstell",
                            open_tabs_in_new_window: self.config.open_tabs_in_new_window,
                        }),
                    ));
                }
            }
            Inbound::Curation(curation) => {
                let urls: Vec<String> = curation.tabs.into_iter().filter_map(|t| t.url).collect();
                match curation.location {
                    CurationLocation::History => effects.select_pages = urls,
                    CurationLocation::Shelf => {
                        for url in urls {
                            // don't pile up duplicates of a page that is already shelved
                            if self.shelf.groups_for_url(&url).any(|g| !g.is_structured()) {
                                continue;
                            }
                            self.save(Group::new("", vec![url]))?;
                        }
                    }
                }
            }
            Inbound::Sequence(update) => {
                // queries on search result pages that led to the last page of the sequence
                if let Some((head, rest)) = update.sequence.split_last()
                    && let Some(head_url) = &head.tab.url
                {
                    for detail in rest {
                        if let Some(q) = detail
                            .tab
                            .url
                            .as_deref()
                            .and_then(urls::search_engine_query)
                        {
                            self.queries.entry(head_url.clone()).or_default().push(q);
                        }
                    }
                }
            }
            Inbound::Ignored(_) => {}
        }
        Ok(effects)
    }

    pub fn handle_disconnected(&mut self, client: ClientId) -> Result<()> {
        if let Some(installation) = self.clients.remove(&client) {
            // another connection of the same browser may still be alive
            if !self.clients.values().any(|i| *i == installation) {
                let changes = self.browser.disconnect(&installation);
                self.apply_visits(changes)?;
            }
        }
        Ok(())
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

    fn save(&mut self, group: Group) -> Result<()> {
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
            .filter_map(|t| Some((t.url.clone()?, t.fav_icon_url.clone()?)))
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
            id: Some(id),
            window_id: Some(1),
            url: Some(url.into()),
            title: Some(format!("title of {url}")),
            active,
            fav_icon_url: Some(format!("{url}/favicon.ico")),
            ..Default::default()
        }
    }

    fn event(kind: BrowserEventType, tabs: Vec<Tab>) -> Inbound {
        Inbound::Event(BrowserEvent {
            kind,
            windows: vec![Window {
                id: Some(1),
                focused: true,
                tabs,
                ..Default::default()
            }],
            runtime_info: RuntimeInfo {
                browser_info: BrowserInfo {
                    name: "Firefox".into(),
                },
                installation_id: "inst".into(),
            },
            removed_tab: None,
        })
    }

    #[test]
    fn group_lifecycle_is_persisted() -> Result<()> {
        let mut g = tablar();
        let (id, _) = g.create_group(
            " research ",
            vec!["https://a.com".into(), "https://b.com".into()],
        )?;
        g.set_starred(&id, true)?;
        g.add_to_group(&id, vec!["https://c.com".into(), "https://a.com".into()])?;
        assert_eq!(g.group(&id).unwrap().label, "research");
        assert_eq!(g.group(&id).unwrap().pages.len(), 3);

        // reload from the same store
        let reloaded = Tablar::open(
            std::mem::replace(&mut g.store, Store::open_in_memory()?),
            Config::default(),
        )?;
        assert_eq!(reloaded.group(&id), g.group(&id));

        g.remove_pages(&[(id.clone(), "https://a.com".into())])?;
        assert_eq!(
            g.group(&id).unwrap().pages,
            vec!["https://b.com", "https://c.com"]
        );
        g.remove_pages(&[
            (id.clone(), "https://b.com".into()),
            (id.clone(), "https://c.com".into()),
        ])?;
        assert!(g.group(&id).is_none(), "empty groups are deleted");
        Ok(())
    }

    #[test]
    fn open_pages_uses_shared_group_label() -> Result<()> {
        let mut g = tablar();
        g.create_group("trip", vec!["a".into(), "b".into()])?;
        g.create_group("", vec!["a".into()])?;
        let effects = g.open_pages(vec!["a".into(), "b".into()]);
        assert_eq!(
            effects.send,
            vec![(
                Target::LastUsed,
                Outbound::OpenTabs(OpenTabsRequest {
                    urls: vec!["a".into(), "b".into()],
                    label: Some("trip".into())
                })
            )]
        );
        let effects = g.open_pages(vec!["x".into()]);
        assert!(matches!(&effects.send[0].1, Outbound::OpenTabs(r) if r.label.is_none()));
        Ok(())
    }

    #[test]
    fn extension_connect_tracks_tabs_visits_and_favicons() -> Result<()> {
        let mut g = tablar();
        let effects = g.handle_message(
            1,
            event(
                BrowserEventType::WsConnected,
                vec![tab(1, "https://a.com", true)],
            ),
        )?;
        // the new client gets the config (which enables its context menus)
        assert_eq!(effects.send.len(), 1);
        assert!(matches!(
            effects.send[0],
            (Target::Client(1), Outbound::Config(_))
        ));
        assert_eq!(
            effects.fetch_favicons,
            vec![FaviconRequest {
                host: "a.com".into(),
                favicon_url: "https://a.com/favicon.ico".into()
            }]
        );
        assert!(g.is_open("https://a.com"));

        // no duplicate fetch while in flight
        let effects = g.handle_message(
            1,
            event(
                BrowserEventType::TabSwitched,
                vec![tab(1, "https://a.com", true)],
            ),
        )?;
        assert!(effects.fetch_favicons.is_empty());
        assert_eq!(g.title("https://a.com"), "title of https://a.com");
        assert!(g.last_visit("https://a.com").is_some());

        let req = FaviconRequest {
            host: "a.com".into(),
            favicon_url: "https://a.com/favicon.ico".into(),
        };
        g.favicon_fetched(
            &req,
            Ok(Favicon {
                favicon_url: req.favicon_url.clone(),
                content_type: "image/png".into(),
                data: vec![1],
            }),
        )?;
        assert!(g.favicon("https://a.com/page").is_some());

        g.handle_disconnected(1)?;
        assert!(!g.is_connected());
        assert!(g.store().load_pages()?[0].1.last_visit.is_some());
        Ok(())
    }

    #[test]
    fn manual_curation_to_shelf_and_history() -> Result<()> {
        let mut g = tablar();
        let curation = |location| {
            Inbound::Curation(ManualCuration {
                runtime_info: RuntimeInfo::default(),
                tabs: vec![tab(1, "u", true)],
                location,
            })
        };
        g.handle_message(1, curation(CurationLocation::Shelf))?;
        g.handle_message(1, curation(CurationLocation::Shelf))?;
        assert_eq!(g.groups().len(), 1, "same page is not shelved twice");

        let effects = g.handle_message(1, curation(CurationLocation::History))?;
        assert_eq!(effects.select_pages, vec!["u"]);
        Ok(())
    }

    #[test]
    fn grouping_a_selection_moves_shelved_pages_and_copies_the_rest() -> Result<()> {
        let mut g = tablar();
        let (shelved, _) = g.create_group("", vec!["s".into()])?;
        let (structured, _) = g.create_group("keep", vec!["k1".into(), "k2".into()])?;
        // an open tab that was never focused: its title comes from the tab
        g.handle_message(
            1,
            event(BrowserEventType::WindowUnfocus, vec![tab(1, "t", false)]),
        )?;
        assert_eq!(g.title("t"), "title of t");

        let selection = vec![
            (Some(shelved.clone()), "s".to_string()),
            (Some(structured.clone()), "k1".to_string()),
            (None, "t".to_string()),
            (None, "s".to_string()),
        ];
        let (id, _) = g.create_group_from("new", &selection)?;
        assert_eq!(g.group(&id).unwrap().pages, vec!["s", "k1", "t"]);
        assert!(g.group(&shelved).is_none(), "the shelved page moved");
        assert_eq!(
            g.group(&structured).unwrap().pages.len(),
            2,
            "structured groups keep their pages"
        );
        assert!(
            g.store()
                .load_pages()?
                .iter()
                .any(|(u, p)| u == "t" && p.title == "title of t")
        );

        let (other, _) = g.create_group("", vec!["o".into()])?;
        g.add_selection_to_group(
            &structured,
            &[
                (Some(other.clone()), "o".into()),
                (Some(structured.clone()), "k1".into()),
            ],
        )?;
        assert_eq!(g.group(&structured).unwrap().pages, vec!["k1", "k2", "o"]);
        assert!(g.group(&other).is_none());
        Ok(())
    }

    #[test]
    fn search_sequences_propose_labels() -> Result<()> {
        let mut g = tablar();
        let nav = |url: &str| NavigationDetail {
            tab: Tab {
                url: Some(url.into()),
                ..Default::default()
            },
        };
        g.handle_message(
            1,
            Inbound::Sequence(SequenceUpdate {
                sequence: vec![
                    nav("https://www.google.com/search?q=gpui+text+input"),
                    nav("https://zed.dev/docs"),
                ],
            }),
        )?;
        assert_eq!(
            g.propose_label(&["https://zed.dev/docs".into()]),
            "gpui text input"
        );
        Ok(())
    }
}
