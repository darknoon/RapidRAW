#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//! Persistent per-asset resource index. No `crate::` references.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use super::paths::{asset_dir_name, cache_path};
use super::pick::{self, ResourceInfo, ResourceKind};

pub const INDEX_FILE: &str = ".index-v1.json";

/// One resource in the index, as stored on disk.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Res {
    /// safe file name
    pub n: String,
    pub raw: bool,
}

/// One asset's indexed resources.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Entry {
    /// `PHAsset.modificationDate` in secs since epoch. Stale when the fetched
    /// row's `modified` differs from this (or is absent).
    pub m: i64,
    /// .photo resource
    pub p: Option<Res>,
    /// .alternatePhoto resource
    pub a: Option<Res>,
}

#[derive(Serialize, Deserialize)]
struct FileV1 {
    version: u32,
    entries: HashMap<String, Entry>,
}

/// The persistent index, keyed by localIdentifier.
#[derive(Default)]
pub struct Index {
    pub entries: HashMap<String, Entry>,
}

impl Index {
    pub fn load(root: &Path) -> Index {
        let path = root.join(INDEX_FILE);
        let Ok(text) = fs::read_to_string(&path) else {
            return Index::default();
        };
        let Ok(file) = serde_json::from_str::<FileV1>(&text) else {
            return Index::default();
        };
        if file.version != 1 {
            return Index::default();
        }
        Index {
            entries: file.entries,
        }
    }

    /// Atomic write (temp file + rename).
    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        fs::create_dir_all(root)?;
        let path = root.join(INDEX_FILE);
        let tmp = root.join(format!(".index-v1.json.tmp.{}", std::process::id()));
        let file = FileV1 {
            version: 1,
            entries: self.entries.clone(),
        };
        fs::write(
            &tmp,
            serde_json::to_string_pretty(&file).expect("serialize index"),
        )?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }
}

/// One asset row as returned by the PhotoKit layer.
#[derive(Debug, Clone)]
pub struct AssetRow {
    pub local_id: String,
    /// creationDate in secs since epoch
    pub created: Option<i64>,
    /// modificationDate in secs since epoch
    pub modified: Option<i64>,
}

/// What `resolve` returns for each resolvable row.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub local_id: String,
    pub path: PathBuf,
    pub created: Option<i64>,
}

/// The fetcher signature: given ids that need (re)fetching, return their
/// resources (or an error). Called once per listing.
pub type Fetcher<'a> =
    dyn FnMut(&[String]) -> Result<Vec<(String, Vec<pick::ResourceInfo>)>, String> + 'a;

/// Resolve rows to paths using the persistent index.
///
/// - Rows whose entry exists and whose `m` matches `modified` are not refetched.
/// - Everything else is fetched in one call; entries are inserted/updated.
/// - One `pick` per row, with `prefer_raw` and the sidecar check.
pub fn resolve_with(
    index: &mut Index,
    rows: &[AssetRow],
    fetch_missing: &mut Fetcher<'_>,
    root: &Path,
    prefer_raw: bool,
    has_sidecar: impl Fn(&str, &str) -> bool,
) -> (Vec<Resolved>, bool) {
    let mut need: Vec<String> = Vec::new();
    for row in rows {
        let stale = match index.entries.get(&row.local_id) {
            None => true,
            Some(entry) => match row.modified {
                Some(m) => entry.m != m,
                None => true,
            },
        };
        if stale && !need.contains(&row.local_id) {
            need.push(row.local_id.clone());
        }
    }

    let mut changed = false;
    if !need.is_empty() {
        match fetch_missing(&need) {
            Ok(entries) => {
                for (local_id, resources) in entries {
                    let mut photo = None;
                    let mut alternate = None;
                    for r in resources {
                        let res = Res {
                            n: r.name,
                            raw: r.raw,
                        };
                        match r.kind {
                            ResourceKind::Photo => photo = Some(res),
                            ResourceKind::AlternatePhoto => alternate = Some(res),
                        }
                    }
                    let modified = rows
                        .iter()
                        .find(|r| r.local_id == local_id)
                        .and_then(|r| r.modified)
                        .unwrap_or(0);
                    let entry = Entry {
                        m: modified,
                        p: photo,
                        a: alternate,
                    };
                    if index.entries.get(&local_id) != Some(&entry) {
                        changed = true;
                        index.entries.insert(local_id, entry);
                    }
                }
            }
            Err(_) => {
                // keep what we have; rows whose fetch failed are skipped below
            }
        }
    }

    let mut resolved = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(entry) = index.entries.get(&row.local_id) else {
            continue;
        };
        let resource_info = |kind: ResourceKind, res: &Option<Res>| {
            res.as_ref().map(|r| ResourceInfo {
                kind,
                name: r.n.clone(),
                raw: r.raw,
            })
        };
        let mut resource_infos: Vec<ResourceInfo> = Vec::new();
        if let Some(p) = resource_info(ResourceKind::Photo, &entry.p) {
            resource_infos.push(p);
        }
        if let Some(a) = resource_info(ResourceKind::AlternatePhoto, &entry.a) {
            resource_infos.push(a);
        }
        let candidates = pick::classify(&resource_infos);
        let sidecar = |r: &ResourceInfo| has_sidecar(&row.local_id, &r.name);
        let Some(picked) = pick::pick(&candidates, prefer_raw, sidecar) else {
            continue;
        };
        resolved.push(Resolved {
            local_id: row.local_id.clone(),
            path: cache_path(root, &row.local_id, &picked.name),
            created: row.created,
        });
    }
    (resolved, changed)
}

static INDEX: RwLock<Option<Index>> = RwLock::new(None);

/// Resolve rows using the lazily-loaded process-wide index. Saves it on change.
pub fn resolve(
    rows: &[AssetRow],
    fetch_missing: &mut Fetcher<'_>,
    root: &Path,
    prefer_raw: bool,
    has_sidecar: impl Fn(&str, &str) -> bool,
) -> Vec<Resolved> {
    let mut guard = INDEX.write().unwrap();
    let index = guard.get_or_insert_with(|| Index::load(root));
    let (resolved, changed) =
        resolve_with(index, rows, fetch_missing, root, prefer_raw, has_sidecar);
    if changed {
        let _ = index.save(root);
    }
    resolved
}

/// The indexed `m` (modificationDate, secs) for a localIdentifier, if any.
/// Read-only accessor used by the thumbnail cache key. Loads the index
/// lazily (like `resolve`) so thumbnails generated before any listing still
/// get a real cache key.
pub fn entry_modified(root: &Path, local_id: &str) -> Option<i64> {
    if let Some(index) = INDEX.read().unwrap().as_ref() {
        return index.entries.get(local_id).map(|e| e.m);
    }
    let mut guard = INDEX.write().unwrap();
    guard
        .get_or_insert_with(|| Index::load(root))
        .entries
        .get(local_id)
        .map(|e| e.m)
}

/// The sidecar check for the real listing: `<root>/<dir>/<name>.rrdata` exists.
pub fn default_has_sidecar(root: &Path) -> impl Fn(&str, &str) -> bool + '_ {
    move |local_id: &str, file_name: &str| {
        root.join(asset_dir_name(local_id))
            .join(format!("{file_name}.rrdata"))
            .exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(name: &str, raw: bool) -> ResourceInfo {
        ResourceInfo {
            kind: ResourceKind::Photo,
            name: name.to_string(),
            raw,
        }
    }

    fn asset_row(local_id: &str, created: Option<i64>, modified: Option<i64>) -> AssetRow {
        AssetRow {
            local_id: local_id.to_string(),
            created,
            modified,
        }
    }

    /// The temp root used by tests. Each test uses its own dir.
    fn temp_root(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "apple-photos-index-test-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        dir
    }

    #[test]
    fn save_load_round_trip() {
        let root = temp_root("round-trip");
        let mut index = Index::default();
        index.entries.insert(
            "lid-1".to_string(),
            Entry {
                m: 1234,
                p: Some(Res {
                    n: "a.ARW".to_string(),
                    raw: true,
                }),
                a: None,
            },
        );
        index.save(&root).unwrap();
        let loaded = Index::load(&root);
        assert_eq!(loaded.entries["lid-1"].p.as_ref().unwrap().n, "a.ARW");
        assert_eq!(loaded.entries["lid-1"].m, 1234);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn corrupt_file_loads_empty() {
        let root = temp_root("corrupt");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(INDEX_FILE), "not json at all").unwrap();
        assert!(Index::load(&root).entries.is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn version_mismatch_loads_empty() {
        let root = temp_root("version");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(INDEX_FILE),
            r#"{"version":2,"entries":{"lid":{"m":1,"p":null,"a":null}}}"#,
        )
        .unwrap();
        assert!(Index::load(&root).entries.is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn stale_m_refetches_only_that_id() {
        let root = temp_root("stale");
        let mut index = Index::default();
        index.entries.insert(
            "lid-1".to_string(),
            Entry {
                m: 100,
                p: Some(Res {
                    n: "a.ARW".to_string(),
                    raw: true,
                }),
                a: None,
            },
        );
        index.entries.insert(
            "lid-2".to_string(),
            Entry {
                m: 200,
                p: Some(Res {
                    n: "b.JPG".to_string(),
                    raw: false,
                }),
                a: None,
            },
        );

        let mut calls = Vec::new();
        let mut fetcher = |ids: &[String]| -> Result<Vec<(String, Vec<ResourceInfo>)>, String> {
            calls.push(ids.to_vec());
            Ok(ids
                .iter()
                .map(|id| (id.clone(), vec![resource("c.HEIC", false)]))
                .collect())
        };

        let rows = vec![
            asset_row("lid-1", Some(100), Some(999)), // stale
            asset_row("lid-2", Some(200), Some(200)), // fresh
        ];
        let (_resolved, _changed) = resolve_with(
            &mut index,
            &rows,
            &mut fetcher,
            &root,
            false,
            |_lid, _name| false,
        );
        assert_eq!(calls, vec![vec!["lid-1".to_string()]]);
        assert_eq!(index.entries["lid-1"].p.as_ref().unwrap().n, "c.HEIC");
        assert_eq!(index.entries["lid-2"].p.as_ref().unwrap().n, "b.JPG");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_counts_fetches_across_runs() {
        let root = temp_root("count");
        let mut index = Index::default();
        let rows = vec![
            asset_row("lid-1", Some(1), Some(10)),
            asset_row("lid-2", Some(2), Some(20)),
        ];
        let mut calls: Vec<Vec<String>> = Vec::new();
        let r1 = {
            let mut fetcher = |ids: &[String]| -> Result<Vec<(String, Vec<ResourceInfo>)>, String> {
                calls.push(ids.to_vec());
                Ok(ids
                    .iter()
                    .map(|id| (id.clone(), vec![resource("a.ARW", true)]))
                    .collect())
            };
            let (r1, _c) = resolve_with(
                &mut index,
                &rows,
                &mut fetcher,
                &root,
                true,
                |_lid, _name| false,
            );
            r1
        };
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].len(), 2);
        assert_eq!(r1.len(), 2);

        let r2 = {
            let mut fetcher = |ids: &[String]| -> Result<Vec<(String, Vec<ResourceInfo>)>, String> {
                calls.push(ids.to_vec());
                Ok(ids
                    .iter()
                    .map(|id| (id.clone(), vec![resource("a.ARW", true)]))
                    .collect())
            };
            let (r2, _c2) = resolve_with(
                &mut index,
                &rows,
                &mut fetcher,
                &root,
                true,
                |_lid, _name| false,
            );
            r2
        };
        assert_eq!(calls.len(), 1, "second run makes 0 fetches");
        assert_eq!(r1, r2);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_skips_when_pick_fails() {
        let root = temp_root("pick-fail");
        let mut index = Index::default();
        let rows = vec![asset_row("lid-1", Some(1), Some(10))];
        let mut fetcher = |ids: &[String]| -> Result<Vec<(String, Vec<ResourceInfo>)>, String> {
            Ok(ids.iter().map(|id| (id.clone(), vec![])).collect())
        };
        let (resolved, _changed) = resolve_with(
            &mut index,
            &rows,
            &mut fetcher,
            &root,
            true,
            |_lid, _name| false,
        );
        assert!(resolved.is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn fetch_failure_leaves_rows_unresolved_but_does_not_panic() {
        let root = temp_root("fetch-fail");
        let mut index = Index::default();
        let rows = vec![asset_row("lid-1", Some(1), Some(10))];
        let mut fetcher = |_ids: &[String]| -> Result<Vec<(String, Vec<ResourceInfo>)>, String> {
            Err("boom".to_string())
        };
        let (resolved, _changed) = resolve_with(
            &mut index,
            &rows,
            &mut fetcher,
            &root,
            true,
            |_lid, _name| false,
        );
        assert!(resolved.is_empty());
        fs::remove_dir_all(&root).ok();
    }
}
