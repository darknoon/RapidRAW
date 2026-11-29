use std::path::Path;
use tauri::AppHandle;

use super::{Capabilities, LibrarySource, PlaceholderThumb, SourceId};
use crate::app::settings::AppSettings;

/// Thin adapter over `crate::integrations::immich` (kept unchanged).
pub struct Immich;

impl LibrarySource for Immich {
    const ID: SourceId = SourceId::Immich;
    const CAPS: Capabilities = Capabilities {
        read_only: false,
        remote_trash: true,
        writable_albums: true,
        export_inbox: true,
        edit_sync: true,
    };
    const ALBUM_PREFIX: &'static str = "immich:";

    fn owns(&self, path: &Path) -> bool {
        crate::integrations::immich::is_remote(path)
    }

    fn is_placeholder(&self, path: &Path) -> bool {
        crate::integrations::immich::is_placeholder(path)
    }

    fn start(&self, app: &AppHandle) {
        crate::integrations::immich::start(app);
    }

    fn apply_settings(&self, settings: &AppSettings) {
        crate::integrations::immich::apply_settings(&settings.immich);
    }

    fn clear_cache(&self, app: &AppHandle) -> Result<(), String> {
        crate::integrations::immich::clear_cache(app)
    }

    async fn ensure_local(&self, app: &AppHandle, path: &Path) -> Result<(), String> {
        crate::integrations::immich::ensure_local(app, path).await
    }

    async fn fetch_edits(&self, app: &AppHandle, path: &Path) {
        crate::integrations::immich::fetch_edits(app, path).await;
    }

    fn placeholder_thumbnail(
        &self,
        app: &AppHandle,
        path_str: &str,
        thumb_cache_dir: &Path,
    ) -> PlaceholderThumb {
        crate::integrations::immich::placeholder_thumbnail(app, path_str, thumb_cache_dir)
    }

    fn trash(
        &self,
        app: &AppHandle,
        paths: Vec<String>,
        whole_stack: bool,
    ) -> Result<Vec<String>, String> {
        crate::integrations::immich::trash_remote(app, paths, whole_stack)
    }

    fn add_to_album(
        &self,
        app: &AppHandle,
        album_id: &str,
        paths: &[String],
    ) -> Option<Result<(), String>> {
        crate::integrations::immich::add_to_album(app, album_id, paths)
    }

    fn on_exported(&self, app: &AppHandle, src: &str, out: &Path) -> Result<(), String> {
        crate::integrations::immich::on_exported(app, src, out)
    }
}
