#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use tauri::{AppHandle, Manager};

#[cfg(any(target_os = "macos", test))]
mod cache;
pub mod commands;
mod config;
#[cfg(target_os = "macos")]
mod files;
#[cfg(any(target_os = "macos", test))]
mod filter;
#[cfg(any(target_os = "macos", test))]
mod index;
#[cfg(target_os = "macos")]
mod listing;
#[cfg(any(target_os = "macos", test))]
mod paths;
#[cfg(target_os = "macos")]
pub mod photokit;
#[cfg(any(target_os = "macos", test))]
mod pick;
#[cfg(target_os = "macos")]
mod thumbnails;

pub use config::ApplePhotosSettings;

pub const ALBUM_PREFIX: &str = "apple-photos:";
pub const CACHE_DIR_NAME: &str = "apple-photos";

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static SETTINGS: OnceLock<RwLock<ApplePhotosSettings>> = OnceLock::new();
static PREV_LIMIT: OnceLock<RwLock<Option<u32>>> = OnceLock::new();

fn prev_limit() -> &'static RwLock<Option<u32>> {
    PREV_LIMIT.get_or_init(|| RwLock::new(None))
}

/// The cache root, set by [`start`]. `None` before `start` (tests set it
/// through [`set_root`]).
pub fn root() -> Option<PathBuf> {
    ROOT.get().cloned()
}

/// Store the cache root (used by tests; `start` calls this on launch).
pub fn set_root(path: PathBuf) {
    let _ = ROOT.set(path);
}

/// The current settings (defaults if never applied).
pub fn settings() -> ApplePhotosSettings {
    settings_lock().read().unwrap().clone()
}

/// Store the settings. Used by [`apply_settings`] and tests.
pub fn set_settings(s: ApplePhotosSettings) {
    *settings_lock().write().unwrap() = s;
}

fn settings_lock() -> &'static RwLock<ApplePhotosSettings> {
    SETTINGS.get_or_init(|| RwLock::new(ApplePhotosSettings::default()))
}

/// GUI start. MUST NOT trigger any permission prompt.
pub fn start(app: &AppHandle) {
    if let Ok(root) = cache_root(app) {
        set_root(root);
    }
    // Seed settings and the previous limit from disk so the startup prune
    // and first-session limit changes work.
    let s = crate::app::settings::load_settings(app.clone())
        .unwrap_or_default()
        .apple_photos;
    *prev_limit().write().unwrap() = Some(s.cache_limit_gb);
    set_settings(s);
    #[cfg(target_os = "macos")]
    {
        let settings = settings();
        if settings.enabled {
            tauri::async_runtime::spawn_blocking(move || {
                let auth = photokit::authorization_status();
                if matches!(auth, photokit::Auth::Authorized | photokit::Auth::Limited)
                    && let Some(root) = root()
                {
                    prune_later(root, settings.cache_limit_gb);
                }
            });
        }
    }
}

/// Prune the cache on a blocking thread. Cheap and prompt-free; pruning is
/// pure filesystem work.
fn prune_later(root: PathBuf, limit_gb: u32) {
    #[cfg(any(target_os = "macos", test))]
    {
        tauri::async_runtime::spawn_blocking(move || {
            cache::prune(&root, u64::from(limit_gb) * 1024 * 1024 * 1024, None);
        });
    }
    #[cfg(not(any(target_os = "macos", test)))]
    {
        let _ = (root, limit_gb);
    }
}

/// Store the settings; on cache_limit_gb change, pruning happens later.
pub fn apply_settings(s: &ApplePhotosSettings) {
    let prev = {
        let mut g = prev_limit().write().unwrap();
        g.replace(s.cache_limit_gb)
    };
    set_settings(s.clone());
    if let Some(prev_limit) = prev
        && prev_limit != s.cache_limit_gb
        && let Some(root) = root()
    {
        prune_later(root, s.cache_limit_gb);
    }
}

/// Best-effort `.last-used` touch (used by `ensure_sidecar_dir`).
pub fn touch_last_used(dir: &Path) {
    #[cfg(any(target_os = "macos", test))]
    cache::touch_last_used(dir);
    #[cfg(not(any(target_os = "macos", test)))]
    {
        let _ = dir;
    }
}

/// The path is under `<root>/<valid asset-dir>/<file>`. Cheap: runs per listed file.
#[cfg(any(target_os = "macos", test))]
pub fn owns(path: &Path) -> bool {
    match root() {
        Some(root) => paths::asset_for_path(&root, path).is_some(),
        None => false,
    }
}

#[cfg(not(any(target_os = "macos", test)))]
pub fn owns(_path: &Path) -> bool {
    false
}

/// Owned and the original is not on disk.
pub fn is_placeholder(path: &Path) -> bool {
    owns(path) && !path.exists()
}

/// Materialize the original. Ok(()) for unowned paths.
#[cfg(target_os = "macos")]
pub async fn ensure_local(app: &AppHandle, path: &Path) -> Result<(), String> {
    files::ensure_local(app, path).await
}

#[cfg(not(target_os = "macos"))]
pub async fn ensure_local(_app: &AppHandle, _path: &Path) -> Result<(), String> {
    Ok(())
}

/// Placeholder thumbnail for an owned original. None = not mine.
#[cfg(target_os = "macos")]
pub fn placeholder_thumbnail(
    app: &AppHandle,
    path_str: &str,
    thumb_cache_dir: &Path,
) -> Option<Option<(String, String)>> {
    thumbnails::placeholder_thumbnail(app, path_str, thumb_cache_dir)
}

#[cfg(not(target_os = "macos"))]
pub fn placeholder_thumbnail(
    _app: &AppHandle,
    _path_str: &str,
    _thumb_cache_dir: &Path,
) -> Option<Option<(String, String)>> {
    None
}

/// `app_cache_dir()/apple-photos`
pub fn cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    Ok(cache.join(CACHE_DIR_NAME))
}

/// Delete cached originals (keep sidecars).
#[cfg(any(target_os = "macos", test))]
pub fn clear_cache(app: &AppHandle) -> Result<(), String> {
    let root = cache_root(app)?;
    cache::clear_originals(&root, None);
    Ok(())
}

#[cfg(not(any(target_os = "macos", test)))]
pub fn clear_cache(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}
