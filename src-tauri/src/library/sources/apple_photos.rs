use std::path::Path;
use tauri::AppHandle;

use super::{Capabilities, LibrarySource, PlaceholderThumb, SourceId};
use crate::app::settings::AppSettings;

/// Thin adapter over `crate::integrations::apple_photos`.
pub struct ApplePhotos;

impl LibrarySource for ApplePhotos {
    const ID: SourceId = SourceId::ApplePhotos;
    const CAPS: Capabilities = Capabilities {
        read_only: true,
        remote_trash: false,
        writable_albums: false,
        export_inbox: false,
        edit_sync: false,
    };
    const ALBUM_PREFIX: &'static str = crate::integrations::apple_photos::ALBUM_PREFIX;

    fn owns(&self, path: &Path) -> bool {
        crate::integrations::apple_photos::owns(path)
    }

    fn is_placeholder(&self, path: &Path) -> bool {
        crate::integrations::apple_photos::is_placeholder(path)
    }

    fn start(&self, app: &AppHandle) {
        crate::integrations::apple_photos::start(app);
    }

    fn apply_settings(&self, settings: &AppSettings) {
        crate::integrations::apple_photos::apply_settings(&settings.apple_photos);
    }

    fn clear_cache(&self, app: &AppHandle) -> Result<(), String> {
        crate::integrations::apple_photos::clear_cache(app)
    }

    async fn ensure_local(&self, app: &AppHandle, path: &Path) -> Result<(), String> {
        crate::integrations::apple_photos::ensure_local(app, path).await
    }

    fn placeholder_thumbnail(
        &self,
        app: &AppHandle,
        path_str: &str,
        thumb_cache_dir: &Path,
    ) -> PlaceholderThumb {
        crate::integrations::apple_photos::placeholder_thumbnail(app, path_str, thumb_cache_dir)
    }

    // trash, add_to_album, on_exported and fetch_edits use the trait defaults (read-only).
}
