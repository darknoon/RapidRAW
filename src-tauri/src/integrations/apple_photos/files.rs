//! On-demand materialization of an owned original: PhotoKit download,
//! `apple-photos-download` events, cache prune, `.last-used` touch.
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;

use super::{cache, paths, photokit};

static DOWNLOADS: once_cell::sync::Lazy<Semaphore> =
    once_cell::sync::Lazy::new(|| Semaphore::new(3));
static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Materialize the original at `path` if it is owned and not on disk yet.
/// Not-owned paths and already-downloaded files are no-ops.
pub async fn ensure_local(app: &AppHandle, path: &Path) -> Result<(), String> {
    let root = super::root().ok_or_else(|| "Apple Photos cache is not initialized".to_string())?;
    let Some((lid, name)) = paths::asset_for_path(&root, path) else {
        return Ok(());
    };

    // Best-effort: keep the just-approved file out of an in-flight prune.
    cache::touch_last_used(path.parent().unwrap_or(path));

    if !path.exists() {
        let lock = cache::path_lock(path);
        let _guard = lock.lock().await;

        if !path.exists() {
            // Acquire the permit before any fs work so the folder is never
            // created while a download waits or is in flight.
            let _permit = DOWNLOADS.acquire().await.map_err(|e| e.to_string())?;
            let parent = path.parent().unwrap_or(path).to_path_buf();
            std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
            cache::touch_last_used(&parent);
            if !parent.join(cache::LAST_USED).exists() {
                // A sweep may have removed it just after the check: redo once.
                std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
                cache::touch_last_used(&parent);
            }

            let path_str = path.to_string_lossy().into_owned();
            let _ = app.emit(
                "apple-photos-download",
                serde_json::json!({ "path": path_str, "state": "started" }),
            );

            // Unique part name: a timed-out orphan cannot collide with a retry
            // or be taken as a cache hit by materialize.
            let partial = parent.join(format!(
                ".{name}.{}-{}.part",
                std::process::id(),
                PART_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));

            let finished = Arc::new(std::sync::Mutex::new(false));
            let finished2 = finished.clone();
            let path_str2 = path_str.clone();
            let app2 = app.clone();
            let progress: Arc<dyn Fn(f64) + Send + Sync> = Arc::new(move |p: f64| {
                // The handler sends 1.0 even on failure; only emit real progress.
                let done = finished2.lock().unwrap();
                if !*done && p < 1.0 {
                    let _ = app2.emit(
                        "apple-photos-download",
                        serde_json::json!({
                            "path": path_str2,
                            "state": "progress",
                            "progress": p,
                        }),
                    );
                }
            });

            let lid2 = lid.clone();
            let name2 = name.clone();
            let partial2 = partial.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                photokit::materialize(
                    &lid2,
                    &name2,
                    &partial2,
                    Duration::from_secs(15 * 60),
                    progress,
                )
            })
            .await
            .unwrap_or(Err(photokit::KitError::Timeout));

            *finished.lock().unwrap() = true;

            let result = result.and_then(|_| {
                std::fs::rename(&partial, path).map_err(|e| photokit::KitError::Io(e.to_string()))
            });

            match result {
                Ok(_) => {
                    cache::touch_last_used(&parent);
                    let _ = app.emit(
                        "apple-photos-download",
                        serde_json::json!({ "path": path_str, "state": "done" }),
                    );
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&partial);
                    let msg = e.user_message();
                    let _ = app.emit(
                        "apple-photos-download",
                        serde_json::json!({
                            "path": path_str,
                            "state": "error",
                            "error": msg,
                        }),
                    );
                    return Err(msg);
                }
            }

            super::prune_later(root, super::settings().cache_limit_gb);
        }
    }

    cache::touch_last_used(path.parent().unwrap_or(path));
    Ok(())
}
