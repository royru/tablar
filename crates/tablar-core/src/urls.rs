use url::Url;

/// Favicons are cached per host, like in the legacy app.
pub fn host(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

/// `https://www.example.com/a` -> `example.com/a`
pub fn without_protocol(url: &str) -> &str {
    let s = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    s.strip_prefix("www.").unwrap_or(s)
}

/// Extracts the query of a Google or DuckDuckGo search results page.
pub fn search_engine_query(url: &str) -> Option<String> {
    if !(url.starts_with("https://www.google.com/search?")
        || url.starts_with("https://duckduckgo.com/?"))
    {
        return None;
    }
    Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == "q")
        .map(|(_, v)| v.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_protocol_and_www() {
        assert_eq!(
            without_protocol("https://www.rust-lang.org/learn"),
            "rust-lang.org/learn"
        );
        assert_eq!(without_protocol("http://example.com"), "example.com");
        assert_eq!(without_protocol("file:///x"), "file:///x");
    }

    #[test]
    fn extracts_search_queries() {
        assert_eq!(
            search_engine_query("https://www.google.com/search?q=gpui+input&oq=x").as_deref(),
            Some("gpui input")
        );
        assert_eq!(
            search_engine_query("https://duckduckgo.com/?q=rust&t=h_").as_deref(),
            Some("rust")
        );
        assert_eq!(search_engine_query("https://example.com/?q=rust"), None);
    }

    #[test]
    fn host_of_url() {
        assert_eq!(host("https://docs.rs/gpui").as_deref(), Some("docs.rs"));
        assert_eq!(host("not a url"), None);
    }
}
