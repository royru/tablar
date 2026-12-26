use std::collections::{BTreeSet, HashMap};

use crate::model::Group;

/// In-memory index of all groups and of which groups contain a given URL.
#[derive(Default)]
pub struct Shelf {
    groups: HashMap<String, Group>,
    by_url: HashMap<String, BTreeSet<String>>,
}

impl Shelf {
    pub fn new(groups: impl IntoIterator<Item = Group>) -> Self {
        let mut shelf = Shelf::default();
        for g in groups {
            shelf.upsert(g);
        }
        shelf
    }

    pub fn get(&self, id: &str) -> Option<&Group> {
        self.groups.get(id)
    }

    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Group> {
        self.groups.values()
    }

    /// Most recently modified first; ties broken by id for a stable order.
    pub fn sorted(&self) -> Vec<&Group> {
        let mut v: Vec<&Group> = self.groups.values().collect();
        v.sort_by(|a, b| {
            b.ts_modified
                .cmp(&a.ts_modified)
                .then_with(|| a.id.cmp(&b.id))
        });
        v
    }

    pub fn groups_for_url(&self, url: &str) -> impl Iterator<Item = &Group> {
        self.by_url
            .get(url)
            .into_iter()
            .flatten()
            .filter_map(|id| self.groups.get(id))
    }

    pub fn contains_url(&self, url: &str) -> bool {
        self.by_url.contains_key(url)
    }

    pub fn upsert(&mut self, group: Group) {
        self.unindex(&group.id);
        for url in &group.pages {
            self.by_url
                .entry(url.clone())
                .or_default()
                .insert(group.id.clone());
        }
        self.groups.insert(group.id.clone(), group);
    }

    pub fn remove(&mut self, id: &str) -> Option<Group> {
        self.unindex(id);
        self.groups.remove(id)
    }

    fn unindex(&mut self, id: &str) {
        let Some(old) = self.groups.get(id) else {
            return;
        };
        for url in &old.pages {
            if let Some(ids) = self.by_url.get_mut(url) {
                ids.remove(id);
                if ids.is_empty() {
                    self.by_url.remove(url);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, ts: i64, pages: &[&str]) -> Group {
        Group {
            id: id.into(),
            label: String::new(),
            is_starred: false,
            ts_saved: ts,
            ts_modified: ts,
            pages: pages.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn indexes_urls_and_reindexes_on_update() {
        let mut shelf = Shelf::new([group("a", 1, &["u1", "u2"]), group("b", 2, &["u2"])]);
        assert_eq!(shelf.groups_for_url("u2").count(), 2);
        assert_eq!(shelf.sorted()[0].id, "b");

        shelf.upsert(group("a", 3, &["u3"]));
        assert!(!shelf.contains_url("u1"));
        assert_eq!(shelf.groups_for_url("u2").count(), 1);
        assert!(shelf.contains_url("u3"));
        assert_eq!(shelf.sorted()[0].id, "a");

        shelf.remove("b");
        assert!(!shelf.contains_url("u2"));
        assert_eq!(shelf.len(), 1);
    }
}
