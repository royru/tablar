//! What the extension reports: open tabs, visits, searches and favicons.

use std::sync::Arc;

use anyhow::Result;
use log::debug;

use super::{Effects, FaviconRequest, Tablar};
use crate::browser::VisitChange;
use crate::model::{Favicon, now_ms};
use crate::protocol::Inbound;
use crate::server::ClientId;
use crate::urls;

impl Tablar {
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
            Inbound::Opened { request, urls } => effects = self.finish_move(client, request, &urls),
            Inbound::Ping => {}
        }
        Ok(effects)
    }

    pub fn handle_disconnected(&mut self, client: ClientId) -> Result<()> {
        self.trails.retain(|(c, _), _| *c != client);
        self.moves.retain(|_, m| m.to != client);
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
