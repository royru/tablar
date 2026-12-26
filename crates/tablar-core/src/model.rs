use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch (same unit as JS `Date.getTime()`).
pub type Millis = i64;

pub fn now_ms() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or(0)
}

/// Same shape as the legacy `randomId()`: base36, up to 13 characters.
pub fn random_id() -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    (0..12)
        .map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// A curated group of web pages. Unlabeled single-page groups are what the
/// UI calls "the shelf"; everything else is "structured" history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub label: String,
    pub is_starred: bool,
    pub ts_saved: Millis,
    pub ts_modified: Millis,
    /// Page URLs in insertion order, without duplicates.
    pub pages: Vec<String>,
}

impl Group {
    pub fn new(label: impl Into<String>, pages: Vec<String>) -> Self {
        let now = now_ms();
        let mut group = Group {
            id: random_id(),
            label: label.into(),
            is_starred: false,
            ts_saved: now,
            ts_modified: now,
            pages: Vec::new(),
        };
        group.add_pages(pages);
        group
    }

    pub fn is_structured(&self) -> bool {
        self.pages.len() > 1 || !self.label.is_empty()
    }

    /// Appends pages that are not yet part of the group. Returns how many were added.
    pub fn add_pages(&mut self, urls: impl IntoIterator<Item = String>) -> usize {
        let before = self.pages.len();
        for url in urls {
            if !self.pages.contains(&url) {
                self.pages.push(url);
            }
        }
        self.pages.len() - before
    }
}

/// What we know about a page independent of any group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub title: String,
    /// Start of the most recent visit.
    pub last_visit: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Favicon {
    pub favicon_url: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_dedupes_pages_and_classifies_structure() {
        let mut g = Group::new("", vec!["a".into(), "a".into()]);
        assert_eq!(g.pages, vec!["a"]);
        assert!(!g.is_structured());
        assert_eq!(g.add_pages(vec!["a".into(), "b".into()]), 1);
        assert!(g.is_structured());
        assert!(Group::new("label", vec!["a".into()]).is_structured());
    }

    #[test]
    fn random_ids_are_distinct() {
        assert_ne!(random_id(), random_id());
        assert_eq!(random_id().len(), 12);
    }
}
