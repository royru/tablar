//! What is currently open in the connected browsers, and which page the user
//! is looking at. A pure reducer over [`BrowserEvent`]s.

use std::collections::{BTreeMap, HashSet};

use crate::model::Millis;
use crate::protocol::{BrowserEvent, BrowserEventType, Tab, Window};

#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    pub tab_id: Option<i64>,
    pub window_id: Option<i64>,
    pub url: String,
    pub title: String,
    pub browser_name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenWindow {
    pub window_id: Option<i64>,
    pub browser_name: String,
    /// title of the active tab
    pub title: String,
    pub last_focused: Option<Millis>,
    pub tabs: Vec<OpenTab>,
}

/// A change to the page the user is actively looking at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisitChange {
    Started { url: String, title: String },
    Ended { url: String },
}

#[derive(Clone, Debug, PartialEq)]
struct ActivePage {
    url: String,
    tab_id: Option<i64>,
}

struct Installation {
    browser_name: String,
    windows: Vec<Window>,
}

#[derive(Default)]
pub struct BrowserState {
    /// keyed by the extension's installation id, ordered for stable output
    installations: BTreeMap<String, Installation>,
    active: Option<ActivePage>,
    open_urls: HashSet<String>,
}

fn active_tab(tabs: &[Tab]) -> Option<&Tab> {
    tabs.iter().find(|t| t.active)
}

impl BrowserState {
    pub fn is_connected(&self) -> bool {
        !self.installations.is_empty()
    }

    pub fn is_open(&self, url: &str) -> bool {
        self.open_urls.contains(url)
    }

    /// Title of an open tab showing `url`, if any.
    pub fn tab_title(&self, url: &str) -> Option<&str> {
        self.tabs()
            .filter(|t| t.url.as_deref() == Some(url))
            .filter_map(|t| t.title.as_deref())
            .find(|t| !t.is_empty() && *t != url)
    }

    pub fn active_url(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.url.as_str())
    }

    /// All tabs of all connected browsers (for favicon discovery).
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.installations
            .values()
            .flat_map(|i| i.windows.iter().flat_map(|w| w.tabs.iter()))
    }

    /// Open windows, most recently focused first.
    pub fn windows(&self) -> Vec<OpenWindow> {
        let mut out = Vec::new();
        for inst in self.installations.values() {
            for w in &inst.windows {
                let tabs: Vec<OpenTab> = w
                    .tabs
                    .iter()
                    .filter_map(|t| {
                        Some(OpenTab {
                            tab_id: t.id,
                            window_id: w.id,
                            url: t.url.clone()?,
                            title: t.title.clone().unwrap_or_default(),
                            browser_name: inst.browser_name.clone(),
                        })
                    })
                    .collect();
                if tabs.is_empty() {
                    continue;
                }
                let active = active_tab(&w.tabs);
                out.push(OpenWindow {
                    window_id: w.id,
                    browser_name: inst.browser_name.clone(),
                    title: active.and_then(|t| t.title.clone()).unwrap_or_default(),
                    last_focused: active.and_then(|t| t.last_accessed).map(|ms| ms as Millis),
                    tabs,
                });
            }
        }
        out.sort_by_key(|w| std::cmp::Reverse(w.last_focused));
        out
    }

    /// Forget a browser whose extension disconnected.
    pub fn disconnect(&mut self, installation_id: &str) -> Vec<VisitChange> {
        self.installations.remove(installation_id);
        self.recompute_open_urls();
        self.end_active().into_iter().collect()
    }

    pub fn apply(&mut self, event: &BrowserEvent) -> Vec<VisitChange> {
        let info = &event.runtime_info;
        self.installations.insert(
            info.installation_id.clone(),
            Installation {
                browser_name: info.browser_info.name.clone(),
                windows: event.windows.clone(),
            },
        );
        self.recompute_open_urls();

        let focused_active = event
            .windows
            .iter()
            .find(|w| w.focused)
            .and_then(|w| active_tab(&w.tabs))
            .filter(|t| t.url.is_some());

        let mut changes = Vec::new();
        match event.kind {
            BrowserEventType::TabSwitched | BrowserEventType::WindowFocus => {
                if let Some(tab) = focused_active {
                    let url = tab.url.clone().unwrap_or_default();
                    // re-sending the same tab (e.g. focus after focus) is not a new visit
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|a| a.url == url && a.tab_id == tab.id)
                    {
                        return changes;
                    }
                    changes.extend(self.end_active());
                    self.active = Some(ActivePage {
                        url: url.clone(),
                        tab_id: tab.id,
                    });
                    changes.push(VisitChange::Started {
                        url,
                        title: tab.title.clone().unwrap_or_default(),
                    });
                } else if event.kind == BrowserEventType::TabSwitched {
                    // e.g. a tab opened from tablar while the browser is in the background
                    changes.extend(self.end_active());
                }
            }
            BrowserEventType::WindowUnfocus => changes.extend(self.end_active()),
            BrowserEventType::TabRemoved => {
                if let (Some(removed), Some(active)) = (&event.removed_tab, &self.active)
                    && removed.url.as_deref() == Some(active.url.as_str())
                    && removed.id == active.tab_id
                {
                    changes.extend(self.end_active());
                }
            }
            BrowserEventType::WindowResized
            | BrowserEventType::WsConnected
            | BrowserEventType::Unknown => {}
        }
        changes
    }

    fn end_active(&mut self) -> Option<VisitChange> {
        self.active
            .take()
            .map(|a| VisitChange::Ended { url: a.url })
    }

    fn recompute_open_urls(&mut self) {
        self.open_urls = self.tabs().filter_map(|t| t.url.clone()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{BrowserInfo, RuntimeInfo};

    fn tab(id: i64, url: &str, active: bool) -> Tab {
        Tab {
            id: Some(id),
            window_id: Some(1),
            url: Some(url.into()),
            title: Some(url.to_uppercase()),
            active,
            last_accessed: Some(id as f64),
            fav_icon_url: None,
        }
    }

    fn event(kind: BrowserEventType, focused: bool, tabs: Vec<Tab>) -> BrowserEvent {
        BrowserEvent {
            kind,
            windows: vec![Window {
                id: Some(1),
                focused,
                tabs,
                ..Default::default()
            }],
            runtime_info: RuntimeInfo {
                browser_info: BrowserInfo {
                    name: "Chrome".into(),
                },
                installation_id: "i".into(),
            },
            removed_tab: None,
        }
    }

    #[test]
    fn tracks_visits_across_switches_and_unfocus() {
        let mut b = BrowserState::default();
        let changes = b.apply(&event(
            BrowserEventType::TabSwitched,
            true,
            vec![tab(1, "a", true), tab(2, "b", false)],
        ));
        assert_eq!(
            changes,
            vec![VisitChange::Started {
                url: "a".into(),
                title: "A".into()
            }]
        );
        assert!(b.is_open("b"));

        let changes = b.apply(&event(
            BrowserEventType::TabSwitched,
            true,
            vec![tab(1, "a", false), tab(2, "b", true)],
        ));
        assert_eq!(
            changes,
            vec![
                VisitChange::Ended { url: "a".into() },
                VisitChange::Started {
                    url: "b".into(),
                    title: "B".into()
                }
            ]
        );

        // repeated focus on the same tab is not a new visit
        assert!(
            b.apply(&event(
                BrowserEventType::WindowFocus,
                true,
                vec![tab(2, "b", true)]
            ))
            .is_empty()
        );

        let changes = b.apply(&event(
            BrowserEventType::WindowUnfocus,
            false,
            vec![tab(2, "b", true)],
        ));
        assert_eq!(changes, vec![VisitChange::Ended { url: "b".into() }]);
        assert_eq!(b.active_url(), None);
    }

    #[test]
    fn closing_the_active_tab_ends_the_visit() {
        let mut b = BrowserState::default();
        b.apply(&event(
            BrowserEventType::WindowFocus,
            true,
            vec![tab(1, "a", true)],
        ));
        let mut ev = event(BrowserEventType::TabRemoved, true, vec![]);
        ev.removed_tab = Some(tab(1, "a", true));
        assert_eq!(b.apply(&ev), vec![VisitChange::Ended { url: "a".into() }]);
        assert!(!b.is_open("a"));
        assert!(b.windows().is_empty());
    }

    #[test]
    fn disconnect_forgets_windows() {
        let mut b = BrowserState::default();
        b.apply(&event(
            BrowserEventType::WsConnected,
            true,
            vec![tab(1, "a", true)],
        ));
        assert_eq!(b.windows().len(), 1);
        assert_eq!(b.windows()[0].title, "A");
        b.disconnect("i");
        assert!(!b.is_connected());
        assert!(!b.is_open("a"));
    }
}
