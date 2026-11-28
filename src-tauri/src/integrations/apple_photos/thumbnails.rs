//! Placeholder thumbnails for owned originals.
//!
//! Runs on the std-thread thumbnail workers (not the main thread). One small
//! fetch produces both `small` and `medium` (a real 1280px derivative is local
//! for only a small fraction of assets, and fetching it would mean iCloud
//! traffic while browsing).
//!
//! Returns:
//! - `None` — path is not ours; the normal pipeline renders the original
//! - `Some(None)` — we own it, no thumbnail is ready/will come (normal pipeline
//!   falls back while we work)
//! - `Some(Some((small, medium)))` — ready
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde_json::json;
use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;

use super::{index, paths, photokit};

const QUALITY: f64 = 0.85;
const BACKOFF: Duration = Duration::from_secs(600);
const NETWORK_THUMBNAILS: usize = 4;

static IN_FLIGHT: Lazy<std::sync::Mutex<HashSet<String>>> =
    Lazy::new(|| std::sync::Mutex::new(HashSet::new()));
static FAILED: Lazy<std::sync::Mutex<HashMap<String, Instant>>> =
    Lazy::new(|| std::sync::Mutex::new(HashMap::new()));
static NETWORK: Lazy<Semaphore> = Lazy::new(|| Semaphore::new(NETWORK_THUMBNAILS));

/// The thumbnail cache key is stable for a given asset state, so stale files
/// are naturally rebuilt when Photos changes the asset (its modified date
/// changes in the index).
fn thumbnail_paths(
    thumb_cache_dir: &Path,
    asset_dir: &str,
    modified: Option<i64>,
) -> (PathBuf, PathBuf) {
    let m = modified.unwrap_or(0);
    (
        thumb_cache_dir.join(format!("apple_{asset_dir}_{m}_small.jpg")),
        thumb_cache_dir.join(format!("apple_{asset_dir}_{m}_medium.jpg")),
    )
}

fn as_strings(small: &Path, medium: &Path) -> (String, String) {
    (
        small.to_string_lossy().into_owned(),
        medium.to_string_lossy().into_owned(),
    )
}

fn write_thumbnails(small: &Path, medium: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::library::file_ops::write_file_atomic(small, bytes).map_err(|e| e.to_string())?;
    crate::library::file_ops::write_file_atomic(medium, bytes).map_err(|e| e.to_string())?;
    crate::app::storage::record_thumbnail_write(bytes.len() as u64 * 2);
    Ok(())
}

/// Placeholder thumbnail for an owned original. `None` = not ours.
pub fn placeholder_thumbnail(
    app: &AppHandle,
    path_str: &str,
    thumb_cache_dir: &Path,
) -> Option<Option<(String, String)>> {
    let root = super::root()?;
    let (path, _) = crate::library::sidecars::parse_virtual_path(path_str);
    let (lid, _name) = paths::asset_for_path(&root, &path)?;
    if path.exists() {
        // A local original is not a placeholder.
        return None;
    }

    let modified = index::entry_modified(&root, &lid);
    let asset_dir = paths::asset_dir_name(&lid);
    let (small, medium) = thumbnail_paths(thumb_cache_dir, &asset_dir, modified);

    if small.exists() && medium.exists() {
        crate::app::storage::mark_used(&small);
        return Some(Some(as_strings(&small, &medium)));
    }

    let auth = photokit::authorization_status();
    if !matches!(auth, photokit::Auth::Authorized | photokit::Auth::Limited) {
        // Never prompt; fall back to the normal pipeline.
        return Some(None);
    }

    let settings = crate::app::settings::load_settings(app.clone()).unwrap_or_default();
    let max_px = settings.small_thumbnail_resolution.unwrap_or(480);

    match photokit::thumbnail_jpeg(&lid, max_px, false, QUALITY) {
        Ok(bytes) => {
            if let Err(e) = write_thumbnails(&small, &medium, &bytes) {
                log::warn!("Apple Photos thumbnail write failed: {e}");
                return Some(None);
            }
            Some(Some(as_strings(&small, &medium)))
        }
        Err(e) if e.needs_network() => {
            // iCloud wants network access: retry in the background with
            // network allowed, deduped and backed off.
            let key = lid;
            {
                let mut failed = FAILED.lock().unwrap();
                if let Some(at) = failed.get(&key) {
                    if at.elapsed() < BACKOFF {
                        return Some(None);
                    }
                    failed.remove(&key);
                }
            }
            if !IN_FLIGHT.lock().unwrap().insert(key.clone()) {
                return Some(None);
            }

            let app = app.clone();
            let path_str = path_str.to_string();
            let small = small.clone();
            let medium = medium.clone();
            let small2 = small.clone();
            let medium2 = medium.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = NETWORK.acquire().await;
                let app2 = app.clone();
                let path2 = path_str.clone();
                let key2 = key.clone();
                let result = tauri::async_runtime::spawn_blocking(move || {
                    let bytes = photokit::thumbnail_jpeg(&key2, max_px, true, QUALITY)?;
                    if let Err(e) = write_thumbnails(&small2, &medium2, &bytes) {
                        log::warn!("Apple Photos retry thumbnail write failed: {e}");
                        return Ok(None);
                    }
                    let settings =
                        crate::app::settings::load_settings(app2.clone()).unwrap_or_default();
                    Ok(Some(crate::library::listing::rating_and_edited(
                        &path2, &settings,
                    )))
                })
                .await
                .unwrap_or(Err(photokit::KitError::Timeout));

                IN_FLIGHT.lock().unwrap().remove(&key);
                match result {
                    Ok(Some((rating, is_edited))) => {
                        let (small_s, medium_s) = as_strings(&small, &medium);
                        let _ = app.emit(
                            "thumbnail-generated",
                            json!({
                                "path": path_str,
                                "thumbnailPath": small_s,
                                "previewPath": medium_s,
                                "rating": rating,
                                "is_edited": is_edited,
                            }),
                        );
                    }
                    Ok(None) => {}
                    Err(e) => {
                        FAILED.lock().unwrap().insert(key, Instant::now());
                        log::warn!("Apple Photos thumbnail retry failed: {e:?}");
                    }
                }
            });
            Some(None)
        }
        Err(_) => Some(None),
    }
}
