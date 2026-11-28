//! get_images: fetch rows for an album id, resolve them to paths via the
//! index, and build ImageFiles (plus their virtual copies). Runs on a blocking
//! thread; the Tauri command wraps it in `spawn_blocking`.
use std::collections::HashMap;
use std::path::Path;

use chrono::{Local, TimeZone};
use tauri::AppHandle;

use crate::app::settings::load_settings;
use crate::decode::formats::is_supported_image_file;
use crate::library::listing::{ImageFile, assign_group_ids, build_image_file};

use super::filter;
use super::index;
use super::photokit;
use super::pick;

/// Virtual copies of `path`: sidecars `<name>.<id>.rrdata` in the same folder,
/// returned as `<path>?vc=<id>`. Run for placeholders too, so ratings and
/// virtual copies survive pruning.
fn virtual_copies(path: &Path) -> Vec<(String, String)> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let name = name.to_string_lossy();
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter_map(|file| {
            let file_name = file.file_name().to_string_lossy().into_owned();
            match crate::library::sidecars::parse_sidecar_name(&file_name) {
                Some((base, Some(id))) if base == name => {
                    Some((format!("{}?vc={id}", path.display()), id.to_string()))
                }
                _ => None,
            }
        })
        .collect()
}

/// `{"DateTimeOriginal": local "YYYY-MM-DD HH:MM:SS"}` — the format
/// exif_processing.rs produces. Lets Date-taken sorting work without
/// downloading anything; the normal exif worker never sees placeholders.
fn exif_map(created: Option<i64>) -> Option<HashMap<String, String>> {
    let secs = created?;
    let d = Local.timestamp_opt(secs, 0).single()?;
    let dt = d.format("%Y-%m-%d %H:%M:%S").to_string();
    Some(HashMap::from([("DateTimeOriginal".to_string(), dt)]))
}

pub fn get_images(app: &AppHandle, album_id: &str) -> Result<Vec<ImageFile>, String> {
    let filter = filter::parse(album_id)?;
    let settings = load_settings(app.clone()).unwrap_or_default();
    let root = super::root().ok_or_else(|| "Apple Photos cache is not initialized".to_string())?;

    let rows = photokit::fetch_assets(&filter).map_err(|e| e.user_message())?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut fetcher = |ids: &[String]| -> Result<Vec<(String, Vec<pick::ResourceInfo>)>, String> {
        photokit::resources(ids, 4).map_err(|e| e.user_message())
    };
    let has_sidecar = index::default_has_sidecar(&root);
    let resolved = index::resolve(
        &rows,
        &mut fetcher,
        &root,
        settings.apple_photos.prefer_raw,
        has_sidecar,
    );

    let mut files: Vec<ImageFile> = Vec::new();
    for r in &resolved {
        if !is_supported_image_file(&r.path) {
            continue;
        }
        let created = r.created;
        let modified = created.unwrap_or(0).max(0) as u64;
        let map = exif_map(created);
        let is_placeholder = !r.path.exists();

        let name = r
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let sidecar_path = r.path.with_file_name(format!("{name}.rrdata"));
        let sidecar_exists = sidecar_path.exists();

        let file = build_image_file(
            app,
            &settings,
            &r.path,
            r.path.to_string_lossy().into_owned(),
            &sidecar_path,
            sidecar_exists,
            modified,
            is_placeholder,
        );
        let file = match &map {
            Some(m) => file.with_exif(m.clone()),
            None => file,
        };
        files.push(file);

        for (vpath, copy_id) in virtual_copies(&r.path) {
            let sidecar_path = r.path.with_file_name(format!("{name}.{copy_id}.rrdata"));
            let sidecar_exists = sidecar_path.exists();
            let file = build_image_file(
                app,
                &settings,
                &r.path,
                vpath,
                &sidecar_path,
                sidecar_exists,
                modified,
                is_placeholder,
            );
            let file = match &map {
                Some(m) => file.with_exif(m.clone()),
                None => file,
            };
            files.push(file);
        }
    }

    assign_group_ids(&mut files, &settings);
    Ok(files)
}
