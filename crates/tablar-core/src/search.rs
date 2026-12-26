//! Small in-memory scorer replacing the legacy Lyra index.
//!
//! A query matches page titles, page URLs and group labels token by token.
//! Exact token matches score 1, prefix matches 0.5. Label matches are weighted
//! three times higher than page matches, as in the legacy implementation.

use std::collections::HashMap;

use crate::model::Group;
use crate::shelf::Shelf;

const LABEL_BOOST: f32 = 3.0;

pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn score_tokens(query: &[String], doc: &[String]) -> f32 {
    if doc.is_empty() {
        return 0.0;
    }
    let mut score = 0.0;
    for q in query {
        let best = doc
            .iter()
            .map(|d| {
                if d == q {
                    1.0
                } else if d.starts_with(q.as_str()) {
                    0.5
                } else {
                    0.0
                }
            })
            .fold(0.0f32, f32::max);
        score += best;
    }
    // dampen long documents a little so short, precise titles win
    score / (1.0 + (doc.len() as f32).ln() * 0.1)
}

/// Returns matching group ids, best match first.
pub fn search<'a>(
    query: &str,
    shelf: &'a Shelf,
    title_of: impl Fn(&str) -> Option<&'a str>,
) -> Vec<&'a Group> {
    let query = tokenize(query);
    if query.is_empty() {
        return Vec::new();
    }

    let mut page_scores: HashMap<&str, f32> = HashMap::new();
    let mut scored: Vec<(&Group, f32)> = Vec::new();
    for group in shelf.iter() {
        let mut score = LABEL_BOOST * score_tokens(&query, &tokenize(&group.label));
        for url in &group.pages {
            score += *page_scores.entry(url.as_str()).or_insert_with(|| {
                let mut doc = tokenize(url);
                if let Some(title) = title_of(url) {
                    doc.extend(tokenize(title));
                }
                score_tokens(&query, &doc)
            });
        }
        if score > 0.0 {
            scored.push((group, score));
        }
    }

    scored.sort_by(|(ga, a), (gb, b)| {
        b.total_cmp(a)
            .then_with(|| gb.ts_modified.cmp(&ga.ts_modified))
    });
    scored.into_iter().map(|(g, _)| g).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, label: &str, pages: &[&str]) -> Group {
        Group {
            id: id.into(),
            label: label.into(),
            is_starred: false,
            ts_saved: 0,
            ts_modified: 0,
            pages: pages.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn label_matches_outrank_page_matches() {
        let shelf = Shelf::new([
            group("pages", "", &["https://example.com/rust"]),
            group("label", "Rust learning", &["https://example.com/x"]),
            group("none", "cooking", &["https://example.com/pasta"]),
        ]);
        let ids: Vec<_> = search("rust", &shelf, |_| None)
            .iter()
            .map(|g| g.id.clone())
            .collect();
        assert_eq!(ids, vec!["label", "pages"]);
    }

    #[test]
    fn matches_titles_and_prefixes() {
        let shelf = Shelf::new([group("a", "", &["https://x.org/1"])]);
        let titles = |_: &str| Some("Getting started with GPUI");
        assert_eq!(search("gpu", &shelf, titles).len(), 1);
        assert_eq!(search("started", &shelf, titles).len(), 1);
        assert!(search("zed", &shelf, titles).is_empty());
        assert!(search("  ", &shelf, titles).is_empty());
    }
}
