//! What is currently open in the connected browsers, and which page the user
//! is looking at. A pure reducer over the snapshots that the extension sends.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::model::Millis;
use crate::protocol::{Tab, Window};
use crate::server::ClientId;

#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    /// the browser that the tab belongs to; tab ids are only unique within it
    pub client: ClientId,
    pub tab_id: i64,
    pub url: String,
    pub title: String,
    /// the one that its window shows
    pub active: bool,
}

/// A browser whose extension is connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedBrowser {
    pub client: ClientId,
    /// "Google Chrome"
    pub full_name: String,
    /// short, and different for each: "Chrome", "Firefox", "Firefox 2"
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenWindow {
    pub browser: ConnectedBrowser,
    pub window_id: i64,
    /// title of the active tab
    pub title: String,
    pub last_focused: Option<Millis>,
    pub tabs: Vec<OpenTab>,
}

/// A change to the page the user is actively looking at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisitChange {
    Started {
        url: String,
        title: String,
    },
    /// the page got its title after the visit had started
    Retitled {
        url: String,
        title: String,
    },
    Ended {
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct ActivePage {
    client: ClientId,
    tab_id: i64,
    url: String,
    title: String,
}

#[derive(Default)]
struct Browser {
    name: String,
    windows: Vec<Window>,
    /// window id -> when it was last seen focused
    last_focused: HashMap<i64, Millis>,
}

#[derive(Default)]
pub struct BrowserState {
    /// ordered for stable output
    browsers: BTreeMap<ClientId, Browser>,
    active: Option<ActivePage>,
    open_urls: HashSet<String>,
}

fn active_tab(window: &Window) -> Option<&Tab> {
    window.tabs.iter().find(|t| t.active)
}

impl BrowserState {
    pub fn is_connected(&self) -> bool {
        !self.browsers.is_empty()
    }

    pub fn is_open(&self, url: &str) -> bool {
        self.open_urls.contains(url)
    }

    /// Title of an open tab showing `url`, if any.
    pub fn tab_title(&self, url: &str) -> Option<&str> {
        self.tabs()
            .filter(|t| t.url == url)
            .map(|t| t.title.as_str())
            .find(|t| !t.is_empty() && *t != url)
    }

    /// All tabs of all connected browsers (for favicon discovery).
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.browsers
            .values()
            .flat_map(|b| b.windows.iter().flat_map(|w| w.tabs.iter()))
    }

    pub fn has_tab(&self, client: ClientId, tab_id: i64) -> bool {
        self.browsers.get(&client).is_some_and(|b| {
            b.windows
                .iter()
                .any(|w| w.tabs.iter().any(|t| t.id == tab_id))
        })
    }

    /// In the order in which they connected.
    pub fn browsers(&self) -> Vec<ConnectedBrowser> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        self.browsers
            .iter()
            .map(|(client, browser)| {
                let name = ["Google ", "Microsoft "]
                    .iter()
                    .find_map(|maker| browser.name.strip_prefix(maker))
                    .unwrap_or(&browser.name);
                // several profiles of one browser
                let n = seen.entry(name).or_default();
                *n += 1;
                ConnectedBrowser {
                    client: *client,
                    full_name: browser.name.clone(),
                    name: match *n {
                        1 => name.to_owned(),
                        n => format!("{name} {n}"),
                    },
                }
            })
            .collect()
    }

    pub fn full_name(&self, client: ClientId) -> Option<&str> {
        self.browsers.get(&client).map(|b| b.name.as_str())
    }

    pub fn is_open_in(&self, client: ClientId, url: &str) -> bool {
        self.browsers.get(&client).is_some_and(|b| {
            let mut tabs = b.windows.iter().flat_map(|w| &w.tabs);
            tabs.any(|t| t.url == url)
        })
    }

    /// Open windows, most recently focused first.
    pub fn windows(&self) -> Vec<OpenWindow> {
        let mut out = Vec::new();
        for (connected, (client, browser)) in self.browsers().into_iter().zip(&self.browsers) {
            for w in &browser.windows {
                let tabs: Vec<OpenTab> = w
                    .tabs
                    .iter()
                    .filter(|t| !t.url.is_empty())
                    .map(|t| OpenTab {
                        client: *client,
                        tab_id: t.id,
                        url: t.url.clone(),
                        title: t.title.clone(),
                        active: t.active,
                    })
                    .collect();
                if tabs.is_empty() {
                    continue;
                }
                let active = active_tab(w);
                out.push(OpenWindow {
                    browser: connected.clone(),
                    window_id: w.id,
                    title: active.map(|t| t.title.clone()).unwrap_or_default(),
                    // not seen focused since the browser connected: ask the browser
                    last_focused: browser
                        .last_focused
                        .get(&w.id)
                        .copied()
                        .or_else(|| Some(active?.last_accessed? as Millis)),
                    tabs,
                });
            }
        }
        out.sort_by_key(|w| std::cmp::Reverse(w.last_focused));
        out
    }

    /// Forget a browser whose extension disconnected.
    pub fn disconnect(&mut self, client: ClientId) -> Vec<VisitChange> {
        self.browsers.remove(&client);
        self.recompute_open_urls();
        self.end_active_of(client).into_iter().collect()
    }

    /// Takes over a browser's latest snapshot.
    pub fn apply(
        &mut self,
        client: ClientId,
        name: String,
        windows: Vec<Window>,
        now: Millis,
    ) -> Vec<VisitChange> {
        let browser = self.browsers.entry(client).or_default();
        // a window that just lost the focus had it until now
        for w in browser.windows.iter().chain(&windows) {
            if w.focused {
                browser.last_focused.insert(w.id, now);
            }
        }
        browser
            .last_focused
            .retain(|id, _| windows.iter().any(|w| w.id == *id));
        browser.name = name;
        browser.windows = windows;

        let page = browser
            .windows
            .iter()
            .find(|w| w.focused)
            .and_then(active_tab)
            .filter(|t| !t.url.is_empty())
            .map(|t| ActivePage {
                client,
                tab_id: t.id,
                url: t.url.clone(),
                title: t.title.clone(),
            });
        self.recompute_open_urls();

        let Some(page) = page else {
            // the user may be looking at a page in another browser: leave that one alone
            return self.end_active_of(client).into_iter().collect();
        };
        let mut changes = Vec::new();
        match &self.active {
            Some(a) if (a.client, a.tab_id, &a.url) == (client, page.tab_id, &page.url) => {
                if a.title != page.title {
                    changes.push(VisitChange::Retitled {
                        url: page.url.clone(),
                        title: page.title.clone(),
                    });
                }
            }
            previous => {
                changes.extend(
                    previous
                        .iter()
                        .map(|a| VisitChange::Ended { url: a.url.clone() }),
                );
                changes.push(VisitChange::Started {
                    url: page.url.clone(),
                    title: page.title.clone(),
                });
            }
        }
        self.active = Some(page);
        changes
    }

    fn end_active_of(&mut self, client: ClientId) -> Option<VisitChange> {
        self.active
            .take_if(|a| a.client == client)
            .map(|a| VisitChange::Ended { url: a.url })
    }

    fn recompute_open_urls(&mut self) {
        self.open_urls = self
            .tabs()
            .filter(|t| !t.url.is_empty())
            .map(|t| t.url.clone())
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: i64, url: &str, active: bool) -> Tab {
        Tab {
            id,
            url: url.into(),
            title: url.to_uppercase(),
            active,
            last_accessed: Some(id as f64),
            fav_icon_url: None,
        }
    }

    fn window(id: i64, focused: bool, tabs: Vec<Tab>) -> Window {
        Window { id, focused, tabs }
    }

    fn started(url: &str) -> VisitChange {
        VisitChange::Started {
            url: url.into(),
            title: url.to_uppercase(),
        }
    }

    fn ended(url: &str) -> VisitChange {
        VisitChange::Ended { url: url.into() }
    }

    #[test]
    fn tracks_visits_across_switches_and_unfocus() {
        let mut b = BrowserState::default();
        let mut apply =
            |focused, tabs| b.apply(1, "Chrome".into(), vec![window(1, focused, tabs)], 0);

        let (a, other) = (tab(1, "a", true), tab(2, "b", false));
        assert_eq!(apply(true, vec![a.clone(), other]), vec![started("a")]);
        // the same page again is not a new visit
        assert_eq!(apply(true, vec![a]), vec![]);
        assert_eq!(
            apply(true, vec![tab(1, "a", false), tab(2, "b", true)]),
            vec![ended("a"), started("b")]
        );
        assert_eq!(apply(false, vec![tab(2, "b", true)]), vec![ended("b")]);
        assert_eq!(apply(false, vec![tab(2, "b", true)]), vec![]);
        assert_eq!(b.active, None);
        assert!(b.is_open("b") && !b.is_open("a"));
    }

    #[test]
    fn a_late_title_does_not_start_a_new_visit() {
        let mut b = BrowserState::default();
        let mut page = tab(1, "a", true);
        page.title = "a".into();
        b.apply(1, "Chrome".into(), vec![window(1, true, vec![page])], 0);
        assert_eq!(
            b.apply(
                1,
                "Chrome".into(),
                vec![window(1, true, vec![tab(1, "a", true)])],
                0
            ),
            vec![VisitChange::Retitled {
                url: "a".into(),
                title: "A".into()
            }]
        );
    }

    #[test]
    fn closing_the_active_tab_ends_the_visit() {
        let mut b = BrowserState::default();
        b.apply(
            1,
            "Chrome".into(),
            vec![window(1, true, vec![tab(1, "a", true)])],
            0,
        );
        assert_eq!(b.apply(1, "Chrome".into(), vec![], 0), vec![ended("a")]);
        assert!(!b.is_open("a"));
        assert!(b.windows().is_empty());
    }

    #[test]
    fn switching_browsers_works_in_either_order() {
        let mut b = BrowserState::default();
        let on = |url| vec![window(1, true, vec![tab(1, url, true)])];
        let off = |url| vec![window(1, false, vec![tab(1, url, true)])];
        b.apply(1, "Chrome".into(), on("a"), 0);
        // the new browser reports its focus before the old one reports that it lost it
        assert_eq!(
            b.apply(2, "Brave".into(), on("b"), 0),
            vec![ended("a"), started("b")]
        );
        assert_eq!(b.apply(1, "Chrome".into(), off("a"), 0), vec![]);
        assert_eq!(b.active.as_ref().unwrap().url, "b");
        assert_eq!(b.disconnect(1), vec![]);
        assert_eq!(b.disconnect(2), vec![ended("b")]);
        assert!(!b.is_connected());
    }

    #[test]
    fn browsers_have_short_and_different_names() {
        let mut b = BrowserState::default();
        let names = [
            "Google Chrome",
            "Firefox",
            "Microsoft Edge",
            "Google Chrome",
        ];
        for (client, name) in (1..).zip(names) {
            let url = if client == 1 { "a" } else { "b" };
            b.apply(
                client,
                name.into(),
                vec![window(1, false, vec![tab(1, url, true)])],
                0,
            );
        }
        let names: Vec<_> = b.browsers().into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["Chrome", "Firefox", "Edge", "Chrome 2"]);
        assert_eq!(b.windows().len(), 4);
        assert!(b.is_open_in(1, "a") && !b.is_open_in(2, "a"));
    }

    #[test]
    fn windows_are_sorted_by_last_focus() {
        let mut b = BrowserState::default();
        let two = |first, second| {
            vec![
                window(1, first, vec![tab(10, "a", true)]),
                window(2, second, vec![tab(20, "b", true)]),
            ]
        };
        let titles = |b: &BrowserState| -> Vec<String> {
            b.windows().into_iter().map(|w| w.title).collect()
        };
        // nothing was focused yet: use the browser's own access times
        b.apply(1, "Chrome".into(), two(false, false), 100);
        assert_eq!(titles(&b), ["B", "A"]);
        b.apply(1, "Chrome".into(), two(true, false), 200);
        assert_eq!(titles(&b), ["A", "B"]);
        b.apply(1, "Chrome".into(), two(false, false), 300);
        assert_eq!(b.windows()[0].last_focused, Some(300));
    }
}
