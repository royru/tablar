use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;

use crate::model::Favicon;

/// Downloads (or decodes, for `data:` URLs sent by Firefox) a favicon.
/// Blocking; call it off the UI thread.
pub fn fetch(favicon_url: &str) -> Result<Favicon> {
    if let Some(rest) = favicon_url.strip_prefix("data:") {
        let (meta, payload) = rest.split_once(',').context("malformed data url")?;
        let content_type = meta
            .strip_suffix(";base64")
            .context("only base64 data urls are supported")?;
        ensure_image(content_type)?;
        let data = base64::engine::general_purpose::STANDARD.decode(payload.trim())?;
        return Ok(Favicon {
            favicon_url: favicon_url.into(),
            content_type: content_type.into(),
            data,
        });
    }

    if !favicon_url.starts_with("http") {
        bail!("not a valid favicon url");
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut res = agent.get(favicon_url).call()?;
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or(v).trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| infer_content_type(favicon_url).to_owned());
    ensure_image(&content_type)?;
    let data = res
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()?;
    Ok(Favicon {
        favicon_url: favicon_url.into(),
        content_type,
        data,
    })
}

fn ensure_image(content_type: &str) -> Result<()> {
    if !content_type.starts_with("image/") {
        bail!("unhandled content type [{content_type}]");
    }
    Ok(())
}

fn infer_content_type(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_data_urls() {
        let f = fetch("data:image/png;base64,AQID").unwrap();
        assert_eq!(f.content_type, "image/png");
        assert_eq!(f.data, vec![1, 2, 3]);
        assert!(fetch("data:text/html;base64,AQID").is_err());
        assert!(fetch("chrome://favicon").is_err());
    }

    #[test]
    fn infers_type_from_extension() {
        assert_eq!(
            infer_content_type("https://a.com/favicon.ico?v=2"),
            "image/x-icon"
        );
        assert_eq!(infer_content_type("https://a.com/icon"), "");
    }
}
