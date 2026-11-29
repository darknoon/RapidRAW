mod apple_photos; // adapter → crate::integrations::apple_photos
mod immich; // adapter → crate::integrations::immich (unchanged)
#[cfg(test)]
mod tests;

use crate::app::settings::AppSettings;
use crate::library::sidecars::parse_virtual_path;
use apple_photos::ApplePhotos;
use immich::Immich;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::Path;
use tauri::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceId {
    Immich,
    ApplePhotos,
}

impl SourceId {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Immich => "Immich",
            Self::ApplePhotos => "Apple Photos",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub read_only: bool, // no rename/move/delete/duplicate/writes into the cache folder
    pub remote_trash: bool, // delete goes to the service's trash
    pub writable_albums: bool, // add/remove membership in the source's albums
    pub export_inbox: bool, // on_exported uploads outputs
    pub edit_sync: bool, // fetch_edits pulls remote edits
}

pub type PlaceholderThumb = Option<Option<(String, String)>>; // None = not mine; Some(None) = pending; Some(Some((small, medium)))

pub(crate) trait LibrarySource: Sync + 'static {
    const ID: SourceId;
    const CAPS: Capabilities;
    const ALBUM_PREFIX: &'static str;

    /// `path` is an image path (never a sidecar). Must be cheap: it runs for every listed file.
    fn owns(&self, path: &Path) -> bool;
    /// Owned and the original is not on disk.
    fn is_placeholder(&self, path: &Path) -> bool;
    /// GUI start. MUST NOT trigger any permission prompt.
    fn start(&self, app: &AppHandle);
    fn apply_settings(&self, settings: &AppSettings);
    /// Delete cached originals that haven't been used in the last hour; keep sidecars.
    fn clear_cache(&self, app: &AppHandle) -> Result<(), String>;
    /// Materialize the original. Ok(()) no-op for unowned paths.
    fn ensure_local(
        &self,
        app: &AppHandle,
        path: &Path,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn fetch_edits(&self, _app: &AppHandle, _path: &Path) -> impl Future<Output = ()> + Send {
        async {}
    }
    fn placeholder_thumbnail(
        &self,
        app: &AppHandle,
        path_str: &str,
        thumb_cache_dir: &Path,
    ) -> PlaceholderThumb;
    /// Handle the paths this source owns; return the rest for local deletion.
    /// Default for read-only sources: refuse owned paths. A virtual copy is allowed only when
    /// !whole_stack, because then only its own sidecar is deleted.
    fn trash(
        &self,
        _app: &AppHandle,
        paths: Vec<String>,
        whole_stack: bool,
    ) -> Result<Vec<String>, String> {
        reject_owned(&paths, whole_stack, |p| self.owns(p), Self::ID, "delete").map(|()| paths)
    }
    fn add_to_album(
        &self,
        _app: &AppHandle,
        album_id: &str,
        _paths: &[String],
    ) -> Option<Result<(), String>> {
        album_id
            .starts_with(Self::ALBUM_PREFIX)
            .then(|| Err(read_only_message(Self::ID, "add to its albums")))
    }
    fn on_exported(&self, _app: &AppHandle, _src: &str, _out: &Path) -> Result<(), String> {
        Ok(())
    }
}

// ---- facade: the only API call sites use ----
pub fn source_of(path: &Path) -> Option<SourceId> {
    if ApplePhotos.owns(path) {
        Some(SourceId::ApplePhotos)
    } else if Immich.owns(path) {
        Some(SourceId::Immich)
    } else {
        None
    }
}
pub fn capabilities(id: SourceId) -> Capabilities {
    match id {
        SourceId::Immich => Immich::CAPS,
        SourceId::ApplePhotos => ApplePhotos::CAPS,
    }
}
pub fn is_managed(path: &Path) -> bool {
    source_of(path).is_some()
}
pub fn is_placeholder(path: &Path) -> bool {
    ApplePhotos.is_placeholder(path) || Immich.is_placeholder(path)
}
pub fn deny_read_only(paths: &[String], action: &str) -> Result<(), String> {
    check_read_only_with(paths, action, source_of)
}
pub fn start_all(app: &AppHandle) {
    Immich.start(app);
    ApplePhotos.start(app);
}
pub fn apply_settings(s: &AppSettings) {
    Immich.apply_settings(s);
    ApplePhotos.apply_settings(s);
}
pub fn clear_cache(app: &AppHandle, id: SourceId) -> Result<(), String> {
    match id {
        SourceId::Immich => Immich.clear_cache(app),
        SourceId::ApplePhotos => ApplePhotos.clear_cache(app),
    }
}
pub async fn ensure_local(app: &AppHandle, path: &Path) -> Result<(), String> {
    match source_of(path) {
        Some(SourceId::ApplePhotos) => ApplePhotos.ensure_local(app, path).await,
        _ => Immich.ensure_local(app, path).await, // unregistered → Immich no-op, as today
    }
}
pub async fn fetch_edits(app: &AppHandle, path: &Path) {
    match source_of(path) {
        Some(SourceId::ApplePhotos) => ApplePhotos.fetch_edits(app, path).await,
        _ => Immich.fetch_edits(app, path).await,
    }
}
pub fn placeholder_thumbnail(app: &AppHandle, path_str: &str, dir: &Path) -> PlaceholderThumb {
    let (src, _) = parse_virtual_path(path_str);
    if ApplePhotos.owns(&src) {
        ApplePhotos.placeholder_thumbnail(app, path_str, dir)
    } else {
        Immich.placeholder_thumbnail(app, path_str, dir)
    }
}
pub fn trash(
    app: &AppHandle,
    paths: Vec<String>,
    whole_stack: bool,
) -> Result<Vec<String>, String> {
    let paths = ApplePhotos.trash(app, paths, whole_stack)?; // refuses, never deletes
    Immich.trash(app, paths, whole_stack) // == immich::trash_remote
}
pub fn add_to_album(
    app: &AppHandle,
    album_id: &str,
    paths: &[String],
) -> Option<Result<(), String>> {
    ApplePhotos
        .add_to_album(app, album_id, paths)
        .or_else(|| Immich.add_to_album(app, album_id, paths))
}
pub fn on_exported(app: &AppHandle, src: &str, out: &Path) -> Result<(), String> {
    Immich.on_exported(app, src, out)?;
    ApplePhotos.on_exported(app, src, out)
}
/// Apple-only for now: before a virtual copy or sidecar is written for an image that isn't downloaded, create its folder.
pub fn ensure_sidecar_dir(source_path: &Path) -> std::io::Result<()> {
    if ApplePhotos.is_placeholder(source_path)
        && let Some(p) = source_path.parent()
    {
        std::fs::create_dir_all(p)?;
        crate::integrations::apple_photos::touch_last_used(p);
    }
    Ok(())
}

// ---- pure helpers (unit-tested with fake owners) ----
pub(crate) fn read_only_message(id: SourceId, action: &str) -> String {
    format!(
        "Can't {action}: images from {} are read-only in RapidRAW. Copy them to a folder first.",
        id.display_name()
    )
}
fn reject_owned(
    paths: &[String],
    include_vc: bool,
    owns: impl Fn(&Path) -> bool,
    id: SourceId,
    action: &str,
) -> Result<(), String> {
    let hit = paths
        .iter()
        .any(|p| (include_vc || !p.contains("?vc=")) && owns(&parse_virtual_path(p).0));
    if hit {
        Err(read_only_message(id, action))
    } else {
        Ok(())
    }
}
pub(crate) fn check_read_only_with(
    paths: &[String],
    action: &str,
    owner: impl Fn(&Path) -> Option<SourceId>,
) -> Result<(), String> {
    match paths
        .iter()
        .find_map(|p| owner(&parse_virtual_path(p).0).filter(|id| capabilities(*id).read_only))
    {
        Some(id) => Err(read_only_message(id, action)),
        None => Ok(()),
    }
}
