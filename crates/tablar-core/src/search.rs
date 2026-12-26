//! Small in-memory search.
//!
//! A query matches page titles, page URLs and group labels token by token.
//! Exact token matches score 1, prefix matches 0.5. Label matches are weighted
//! three times higher than page matches.

use std::collections::HashMap;
use std::ops::Range;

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

/// How many words of the query a page matches.
pub fn matched_words(query: &[String], url: &str, title: &str) -> usize {
    let mut doc = tokenize(url);
    doc.extend(tokenize(title));
    query
        .iter()
        .filter(|q| doc.iter().any(|d| d.starts_with(q.as_str())))
        .count()
}

/// The parts of a text that match the query, as byte ranges in order.
pub fn match_ranges(query: &[String], text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut rest = 0;
    while let Some(start) = text[rest..].find(char::is_alphanumeric).map(|i| rest + i) {
        let end = text[start..]
            .find(|c: char| !c.is_alphanumeric())
            .map_or(text.len(), |i| start + i);
        let word = &text[start..end];
        let lower = word.to_lowercase();
        let longest = query
            .iter()
            .filter(|q| lower.starts_with(q.as_str()))
            .map(String::len)
            .max();
        if let Some(len) = longest {
            // lowercase letters can take a different number of bytes
            let mut matched = 0;
            let bytes: usize = word
                .chars()
                .take_while(|c| {
                    let before = matched;
                    matched += c.to_lowercase().map(char::len_utf8).sum::<usize>();
                    before < len
                })
                .map(char::len_utf8)
                .sum();
            ranges.push(start..start + bytes);
        }
        rest = end;
    }
    ranges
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
    fn finds_the_matching_parts_of_a_text() {
        let parts = |query: &str, text: &str| -> Vec<String> {
            match_ranges(&tokenize(query), text)
                .into_iter()
                .map(|r| text[r].to_owned())
                .collect()
        };
        assert_eq!(parts("gpu rust", "GPUI in Rust, trust me"), ["GPU", "Rust"]);
        assert_eq!(parts("r rust", "rust"), ["rust"], "the longest match");
        assert_eq!(parts("zür", "Nach Zürich"), ["Zür"]);
        assert_eq!(parts("i", "İstanbul"), ["İ"], "lowercase is longer");
        assert!(parts("", "text").is_empty());
        assert_eq!(
            matched_words(&tokenize("gpu docs x"), "https://docs.rs", "GPUI"),
            2
        );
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
