#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//! Filesystem cache management: per-path locks, .last-used tracking, pruning.
//! No `crate::` references.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use tokio::sync::Mutex as AsyncMutex;

use super::paths::is_asset_dir_name;

pub const LAST_USED: &str = ".last-used";
/// Never delete anything used within this window.
pub const RECENT_WINDOW_MS: u64 = 3_600_000;
/// `.part` files older than this are swept.
pub const PART_MAX_AGE_MS: u64 = 86_400_000;

/// Serializes prunes so overlapping prunes don't both evict the same files.
static PRUNE_LOCK: StdMutex<()> = StdMutex::new(());

// --- per-path locks ---------------------------------------------------------

static LOCKS: Lazy<StdMutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>> =
    Lazy::new(|| StdMutex::new(HashMap::new()));

/// Get (or create) the async lock guarding a single path. The caller does
/// `let _guard = path_lock(path).lock().await;`.
pub fn path_lock(path: &Path) -> Arc<AsyncMutex<()>> {
    LOCKS
        .lock()
        .unwrap()
        .entry(path.to_path_buf())
        .or_default()
        .clone()
}

/// `<dir>/.last-used` — best-effort, ignoring errors.
pub fn touch_last_used(dir: &Path) {
    let _ = fs::write(dir.join(LAST_USED), b"");
}

/// Is this file one of the original files this cache owns? Mirrors immich.
fn is_original(name: &str) -> bool {
    !(name.starts_with('.') || name.ends_with(".rrdata") || name.ends_with(".rrexif"))
}

fn file_mtime_ms(path: &Path) -> Option<u64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

/// Max(.last-used mtime, file mtime) — used for LRU ranking.
fn last_used_ms(dir: &Path, file: &Path) -> u64 {
    let last_used = file_mtime_ms(&dir.join(LAST_USED)).unwrap_or(0);
    let mtime = file_mtime_ms(file).unwrap_or(0);
    last_used.max(mtime)
}

fn is_part_file(name: &str) -> bool {
    // `.<name>.part` — a partial download that never finished
    name.starts_with('.') && name.ends_with(".part")
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Delete the least recently used originals (ranked by max(.last-used, mtime))
/// until the total is under `limit_bytes`. Skips anything used within the last
/// hour, and `.*.part` files older than 24 h (empty asset folders afterwards).
/// Never deletes sidecars.
pub fn prune(root: &Path, limit_bytes: u64, now_ms_override: Option<u64>) {
    let _serial = PRUNE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let now_ms = now_ms_override.unwrap_or_else(now_ms);
    let cutoff = now_ms.saturating_sub(RECENT_WINDOW_MS);

    let Ok(dirs) = fs::read_dir(root) else { return };
    let mut originals = Vec::new();
    let mut total = 0u64;
    for dir_entry in dirs.filter_map(Result::ok) {
        let dir = dir_entry.path();
        if !is_asset_dir_name(&dir_entry.file_name().to_string_lossy()) {
            continue;
        }
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file_entry in files.filter_map(Result::ok) {
            let path = file_entry.path();
            let name = file_entry.file_name().to_string_lossy().into_owned();
            if !is_original(&name) {
                continue;
            }
            let Ok(meta) = file_entry.metadata() else {
                continue;
            };
            total += meta.len();
            originals.push((last_used_ms(&dir, &path), meta.len(), path));
        }
    }

    if total > limit_bytes {
        originals.sort_by_key(|(used, ..)| *used);
        for (used, size, path) in originals {
            if total <= limit_bytes {
                break;
            }
            if used > cutoff {
                continue;
            }
            // ensure_local may have touched .last-used after the scan above.
            if let Some(dir) = path.parent()
                && last_used_ms(dir, &path) > cutoff
            {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => total = total.saturating_sub(size),
                // Another prune/clear already freed it.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    total = total.saturating_sub(size)
                }
                Err(_) => {}
            }
        }
    }

    // sweep stale .part files and empty asset folders
    let part_cutoff = now_ms.saturating_sub(PART_MAX_AGE_MS);
    let Ok(dirs) = fs::read_dir(root) else { return };
    for dir_entry in dirs.filter_map(Result::ok) {
        let dir = dir_entry.path();
        if !is_asset_dir_name(&dir_entry.file_name().to_string_lossy()) {
            continue;
        }
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file_entry in files.filter_map(Result::ok) {
            let path = file_entry.path();
            let name = file_entry.file_name().to_string_lossy().into_owned();
            if is_part_file(&name)
                && file_mtime_ms(&path)
                    .map(|m| m <= part_cutoff)
                    .unwrap_or(false)
            {
                let _ = fs::remove_file(&path);
            }
        }
        let remaining: Vec<_> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .collect();
        if remaining.is_empty() {
            let _ = fs::remove_dir(&dir);
        }
    }
}

/// Delete every original older than an hour (the "Clear" button). No limit.
pub fn clear_originals(root: &Path, now_ms_override: Option<u64>) {
    prune(root, 0, now_ms_override);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_root(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "apple-photos-cache-test-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dir_name(n: u32) -> String {
        format!("00000000-0000-0000-0000-{:012}", n)
    }

    fn set_mtime(path: &Path, ts: std::time::SystemTime) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(ts)
            .unwrap();
    }

    fn write_original(dir: &Path, name: &str, mtime: std::time::SystemTime) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, b"original-bytes").unwrap();
        set_mtime(&path, mtime);
        path
    }

    #[test]
    fn prune_deletes_oldest_first_until_under_limit() {
        let root = temp_root("prune-order");
        let dir = root.join(dir_name(1));
        let now = std::time::SystemTime::now();
        // three originals: oldest, middle, newest (all older than 1 h)
        let old = write_original(&dir, "a.ARW", now - Duration::from_secs(4 * 3600));
        let mid = write_original(&dir, "b.ARW", now - Duration::from_secs(3 * 3600));
        let new = write_original(&dir, "c.ARW", now - Duration::from_secs(2 * 3600));

        // limit: total (3 * 14 bytes = 42) minus just one file => only one deletion
        let one = fs::metadata(&old).unwrap().len();
        prune(&root, 2 * one, Some(now_ms()));
        assert!(!old.exists(), "oldest file deleted first");
        assert!(mid.exists());
        assert!(new.exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prune_skips_anything_used_within_the_last_hour() {
        let root = temp_root("recent");
        let dir = root.join(dir_name(2));
        let recent = write_original(&dir, "recent.ARW", std::time::SystemTime::now());
        let now_ms = now_ms();
        prune(&root, 0, Some(now_ms));
        assert!(recent.exists(), "recent files are kept even with limit 0");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn clear_originals_keeps_sidecars_and_recent_files() {
        let root = temp_root("clear");
        let dir = root.join(dir_name(3));
        let now = std::time::SystemTime::now();
        let old = write_original(&dir, "old.ARW", now - Duration::from_secs(3 * 3600));
        let fresh = write_original(&dir, "fresh.ARW", now);
        let sidecar = dir.join("old.ARW.rrdata");
        fs::write(&sidecar, b"sidecar").unwrap();

        clear_originals(&root, Some(now_ms()));
        assert!(!old.exists());
        assert!(fresh.exists());
        assert!(sidecar.exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prune_ignores_folders_and_keeps_recent_sidecars() {
        let root = temp_root("sidecars");
        let dir = root.join(dir_name(4));
        let original = write_original(&dir, "a.ARW", std::time::SystemTime::now());
        let sidecar = dir.join("a.ARW.rrdata");
        fs::write(&sidecar, b"sidecar").unwrap();
        let unknown_dir = root.join("not-an-asset-dir");
        fs::create_dir_all(&unknown_dir).unwrap();
        let unknown_file = unknown_dir.join("x.ARW");
        fs::write(&unknown_file, b"x").unwrap();

        prune(&root, 0, Some(now_ms()));
        // original used today -> kept; sidecar always kept; unknown folder untouched
        assert!(original.exists());
        assert!(sidecar.exists());
        assert!(unknown_file.exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prune_keeps_a_folder_with_a_fresh_part_or_last_used() {
        // A folder locked for download (fresh .last-used + in-flight .part)
        // must survive even with limit 0.
        let root = temp_root("locked");
        let dir = root.join(dir_name(6));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(LAST_USED), b"").unwrap();
        let part = dir.join(".a.ARW.1234-0.part");
        fs::write(&part, b"partial").unwrap();

        prune(&root, 0, Some(now_ms()));
        assert!(dir.exists(), "download folder survives the prune");
        assert!(part.exists(), "in-flight .part file survives");
        assert!(dir.join(LAST_USED).exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prune_sweeps_stale_parts_and_empty_asset_dirs() {
        let root = temp_root("parts");
        let dir = root.join(dir_name(5));
        let stale = dir.join(".a.ARW.part");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&stale, b"partial").unwrap();
        set_mtime(
            &stale,
            std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 3600),
        );
        let recent = dir.join(".b.ARW.part");
        fs::write(&recent, b"partial").unwrap();

        prune(&root, u64::MAX, Some(now_ms()));
        assert!(!stale.exists());
        assert!(recent.exists());

        // now remove the recent part and the dir becomes empty -> swept
        fs::remove_file(&recent).unwrap();
        prune(&root, u64::MAX, Some(now_ms()));
        assert!(!dir.exists(), "empty asset folders are removed");
        fs::remove_dir_all(&root).ok();
    }
}
