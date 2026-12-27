//! The application model. This file has its state and how to read it; the commands that change
//! it are in the modules below.

mod changes;
mod events;
mod groups;
mod tabs;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result};
use log::warn;

use self::changes::Recording;
use self::tabs::Move;
use crate::browser::{BrowserState, ConnectedBrowser, OpenWindow};
use crate::config::Config;
use crate::model::{Favicon, Group, Millis, PageMeta};
use crate::protocol::Outbound;
use crate::search;
use crate::server::{ClientId, Target};
use crate::shelf::Shelf;
use crate::store::Store;
use crate::undo::UndoStack;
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
    /// Bring the browser with this name in front of Tablar.
    pub show_browser: Option<String>,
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
    /// tabs to close once the browser that they move to has opened them, by request
    moves: HashMap<u64, Move>,
    last_request: u64,
    favicons: RefCell<HashMap<String, Option<Arc<Favicon>>>>,
    favicons_in_flight: HashSet<String>,
    undo: UndoStack,
    recording: Option<Recording>,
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
            moves: HashMap::new(),
            last_request: 0,
            favicons: RefCell::default(),
            favicons_in_flight: HashSet::new(),
            undo: UndoStack::default(),
            recording: None,
        })
    }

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

    pub fn is_open_in(&self, client: ClientId, url: &str) -> bool {
        self.browser.is_open_in(client, url)
    }

    pub fn browsers(&self) -> Vec<ConnectedBrowser> {
        self.browser.browsers()
    }

    /// The curated groups that have the page.
    pub fn curated_groups(&self, url: &str) -> impl Iterator<Item = &Group> {
        self.shelf.groups_for_url(url).filter(|g| g.is_structured())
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
}
