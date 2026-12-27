//! The tabs of the browsers: which groups they belong to, and commands to open, show, move and
//! close them.

use std::collections::{BTreeMap, HashMap};

use super::{Effects, Tablar};
use crate::browser::OpenTab;
use crate::model::Group;
use crate::protocol::{Outbound, TabRef};
use crate::server::{ClientId, Target};

/// Tabs that are on their way to another browser.
pub(super) struct Move {
    pub(super) to: ClientId,
    tabs: Vec<OpenTab>,
}

/// Pages that are not worth keeping open when the rest of their window moves away.
fn is_blank(url: &str) -> bool {
    let url = url.trim_end_matches('/');
    ["about:blank", "about:newtab", "about:home"].contains(&url) || url.ends_with("://newtab")
}

impl Tablar {
    /// The curated groups that the tabs belong to: first the one with the most tabs, and
    /// among equals the one modified last.
    pub fn groups_of(&self, tabs: &[OpenTab]) -> Vec<&Group> {
        let mut counts: HashMap<&str, (&Group, usize)> = HashMap::new();
        for group in tabs.iter().flat_map(|t| self.curated_groups(&t.url)) {
            counts.entry(&group.id).or_insert((group, 0)).1 += 1;
        }
        let mut groups: Vec<_> = counts.into_values().collect();
        groups.sort_by_key(|(group, n)| std::cmp::Reverse((*n, group.ts_modified, &group.id)));
        groups.into_iter().map(|(group, _)| group).collect()
    }

    /// The tabs of a window by curated group, in the order of [`Self::groups_of`], and then
    /// those without one. A tab in several groups is only in the first.
    pub fn sections(&self, tabs: Vec<OpenTab>) -> Vec<(Option<&Group>, Vec<OpenTab>)> {
        let groups = self.groups_of(&tabs);
        let mut sections: Vec<_> = groups.into_iter().map(|g| (Some(g), Vec::new())).collect();
        sections.push((None, Vec::new()));
        for tab in tabs {
            let section = sections
                .iter_mut()
                .find(|(group, _)| group.is_none_or(|g| g.pages.contains(&tab.url)));
            if let Some((_, tabs)) = section {
                tabs.push(tab);
            }
        }
        sections.retain(|(_, tabs)| !tabs.is_empty());
        sections
    }

    /// Opens pages in a browser, or else in the most recently used one. Several pages of one
    /// labelled group go into a tab group of that name.
    pub fn open_pages(&self, urls: Vec<String>, browser: Option<ClientId>) -> Effects {
        let label = (urls.len() > 1)
            .then(|| self.shared_group(&urls))
            .flatten()
            .map(|g| g.label.clone());
        Effects::default().send(
            browser.map_or(Target::LastUsed, Target::Client),
            Outbound::OpenTabs {
                urls,
                label,
                new_window: self.config.open_tabs_in_new_window,
                request: None,
            },
        )
    }

    pub fn show_tab(&self, tab: &OpenTab) -> Effects {
        Effects {
            show_browser: self.browser.full_name(tab.client).map(str::to_owned),
            ..Default::default()
        }
        .send(
            Target::Client(tab.client),
            Outbound::ShowTab { id: tab.tab_id },
        )
    }

    /// Opens web pages in a new window of another browser, in a tab group if there is a
    /// `label`. Their tabs are closed when that browser says that it opened them, so none can
    /// get lost.
    pub fn move_tabs(
        &mut self,
        tabs: Vec<OpenTab>,
        label: Option<String>,
        to: ClientId,
    ) -> Effects {
        let urls: Vec<String> = tabs
            .iter()
            .filter(|t| t.url.starts_with("http"))
            .map(|t| t.url.clone())
            .collect();
        if urls.is_empty() {
            return Effects::default();
        }
        self.last_request += 1;
        self.moves.insert(self.last_request, Move { to, tabs });
        Effects::default().send(
            Target::Client(to),
            Outbound::OpenTabs {
                label: label.filter(|label| !label.is_empty() && urls.len() > 1),
                urls,
                new_window: true,
                request: Some(self.last_request),
            },
        )
    }

    pub(super) fn finish_move(
        &mut self,
        client: ClientId,
        request: u64,
        opened: &[String],
    ) -> Effects {
        if opened.is_empty() || self.moves.get(&request).is_none_or(|m| m.to != client) {
            return Effects::default();
        }
        let tabs = self.moves.remove(&request).map(|m| m.tabs);
        self.close_tabs(
            tabs.into_iter()
                .flatten()
                .filter(|t| opened.contains(&t.url) || is_blank(&t.url))
                .collect(),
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
}
