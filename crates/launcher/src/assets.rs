//! Embedded assets for the launcher: the full Lucide/GPUI Kit icon catalog plus the project logo.
//!
//! The embedded PNG and the executable icon are exports of the same SVG.

use std::borrow::Cow;

use gpui_kit::assets::AllAssets;
use gpui_kit::{AssetSource, Result, SharedString};

/// Asset path used with `img("logo.png")`.
pub const LOGO_PATH: &str = "logo.png";

/// Logical size of the logo on the About page.
pub const ABOUT_LOGO_SIZE: u32 = 64;

/// Bytes of `assets/logo.png`, embedded at compile time.
pub const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo.png");

/// Asset source: `AllAssets` (icons + component icons) with the application logo on top.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO_PATH {
            return Ok(Some(Cow::Borrowed(LOGO_PNG)));
        }
        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = AllAssets.list(path)?;
        if LOGO_PATH.starts_with(path) {
            items.push(LOGO_PATH.into());
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_logo_is_embedded_at_twice_its_display_size() {
        assert!(LOGO_PNG.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        let loaded = AppAssets.load(LOGO_PATH).unwrap().unwrap();
        assert_eq!(loaded.as_ref(), LOGO_PNG);
        // GPUI's D3D atlas has no mipmaps. Keep a prefiltered 2x export for the 64 px logo.
        let size = (2 * ABOUT_LOGO_SIZE).to_be_bytes();
        assert_eq!(&loaded[16..20], &size);
        assert_eq!(&loaded[20..24], &size);
    }

    #[test]
    fn icons_still_resolve_through_all_assets() {
        let svg = AppAssets.load("icons/play.svg").unwrap().unwrap();
        assert!(svg.starts_with(b"<svg") || String::from_utf8_lossy(&svg).contains("<svg"));
        // Icons outside the default 107-icon bundle must be present too (e.g. Download, Trash).
        assert!(AppAssets.load("icons/download.svg").unwrap().is_some());
        assert!(AppAssets.load("icons/trash.svg").unwrap().is_some());
    }

    #[test]
    fn listing_includes_the_logo() {
        let items = AppAssets.list("").unwrap();
        assert!(items.iter().any(|item| item.as_ref() == LOGO_PATH));
        let logo_only = AppAssets.list("logo").unwrap();
        assert_eq!(logo_only.len(), 1);
        assert_eq!(logo_only[0].as_ref(), LOGO_PATH);
    }

    #[test]
    fn missing_asset_is_an_error_not_a_panic() {
        assert!(AppAssets.load("icons/definitely-not-an-icon.svg").is_err());
    }
}
