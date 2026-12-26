use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{Image, ImageFormat};
use tablar_core::Favicon;

/// Decoded-image handles per favicon URL, so gpui can cache the rendered textures.
#[derive(Default)]
pub struct FaviconCache(HashMap<String, Option<Arc<Image>>>);

impl FaviconCache {
    pub fn get(&mut self, favicon: &Favicon) -> Option<Arc<Image>> {
        self.0
            .entry(favicon.favicon_url.clone())
            .or_insert_with(|| {
                let format = format_of(&favicon.content_type, &favicon.data)?;
                Some(Arc::new(Image::from_bytes(format, favicon.data.clone())))
            })
            .clone()
    }
}

fn format_of(content_type: &str, data: &[u8]) -> Option<ImageFormat> {
    let mime = content_type.split(';').next().unwrap_or("").trim();
    Some(match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/svg+xml" => ImageFormat::Svg,
        "image/bmp" => ImageFormat::Bmp,
        "image/tiff" => ImageFormat::Tiff,
        "image/x-icon" | "image/vnd.microsoft.icon" | "image/ico" => ImageFormat::Ico,
        // servers mislabel favicons; sniff the common signatures
        _ if data.starts_with(b"\x89PNG") => ImageFormat::Png,
        _ if data.starts_with(&[0, 0, 1, 0]) => ImageFormat::Ico,
        _ if data.starts_with(&[0xff, 0xd8]) => ImageFormat::Jpeg,
        _ if data.starts_with(b"GIF8") => ImageFormat::Gif,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_content_types_and_sniffs() {
        assert!(matches!(
            format_of("image/x-icon;charset=UTF-8", &[]),
            Some(ImageFormat::Ico)
        ));
        assert!(matches!(
            format_of("application/octet-stream", b"\x89PNG...."),
            Some(ImageFormat::Png)
        ));
        assert!(format_of("text/html", b"<html>").is_none());
    }
}
