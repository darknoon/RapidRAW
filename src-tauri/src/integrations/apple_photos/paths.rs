#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//! Pure path scheme for the Apple Photos cache. No `crate::` references.

use std::path::{Path, PathBuf};

/// `<UUID>/L0/001` → `<UUID>_L0_001`.
pub fn asset_dir_name(local_id: &str) -> String {
    local_id.replace('/', "_")
}

/// `<UUID>_L0_001` → `<UUID>/L0/001`. Returns None for names that don't
/// look like a directory name (see `is_asset_dir_name`).
pub fn local_id_from_dir_name(dir: &str) -> Option<String> {
    if !is_asset_dir_name(dir) {
        return None;
    }
    Some(dir.replace('_', "/"))
}

/// `^[0-9A-Fa-f]{8}(-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}(_[A-Za-z0-9]+)*$`
pub fn is_asset_dir_name(name: &str) -> bool {
    let mut parts = name.split('_');
    let uuid = parts.next().unwrap_or("");
    if !is_uuid(uuid) {
        return false;
    }
    parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_uuid(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let segments = [(0usize, 8usize), (9, 13), (14, 18), (19, 23), (24, 36)];
    if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
        return false;
    }
    segments.iter().all(|&(start, end)| {
        bytes[start..end]
            .iter()
            .all(|b| (*b as char).is_ascii_hexdigit())
    })
}

/// Make a file name safe to store on disk in a cache folder.
///
/// `/`, `\`, `:` and the NUL byte become `_`; leading dots are stripped
/// (a name must not be a dotfile); the result is never empty and never `.`/`..`.
pub fn safe_file_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '/' | '\\' | ':' | '\0' => out.push('_'),
            _ => out.push(c),
        }
    }
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() || out == "." || out == ".." {
        out = "original".to_string();
    }
    out
}

/// `<root>/<asset-dir>/<safe_file_name(file_name)>`
pub fn cache_path(root: &Path, local_id: &str, file_name: &str) -> PathBuf {
    root.join(asset_dir_name(local_id))
        .join(safe_file_name(file_name))
}

/// Exactness check for listing + placeholder paths. Accepts a path only when all of:
/// - it is exactly `root/<valid asset-dir>/<name>` (two components, nothing in between)
/// - `name` does not start with `.` and does not end in `.rrdata` or `.rrexif`
///
/// Returns `(localIdentifier, file name)`.
pub fn asset_for_path(root: &Path, path: &Path) -> Option<(String, String)> {
    let rel = path.strip_prefix(root).ok()?;
    let mut comps = rel.components();
    let dir = comps.next()?.as_os_str().to_str()?;
    let name = comps.next()?.as_os_str().to_str()?;
    if comps.next().is_some() {
        return None;
    }
    if !is_asset_dir_name(dir) {
        return None;
    }
    if name.is_empty() || name.starts_with('.') {
        return None;
    }
    if name.ends_with(".rrdata") || name.ends_with(".rrexif") {
        return None;
    }
    let local_id = local_id_from_dir_name(dir)?;
    Some((local_id, name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_name_round_trips_local_identifier() {
        let lid = "01234567-89ab-cdef-0123-456789abcdef/L0/001";
        let dir = asset_dir_name(lid);
        assert_eq!(dir, "01234567-89ab-cdef-0123-456789abcdef_L0_001");
        assert_eq!(local_id_from_dir_name(&dir).as_deref(), Some(lid));
    }

    #[test]
    fn invalid_dir_names_are_rejected() {
        assert!(!is_asset_dir_name(""));
        assert!(!is_asset_dir_name("not-a-uuid"));
        assert!(!is_asset_dir_name(
            "01234567-89ab-cdef-0123-456789abcdef_L0!"
        ));
        assert!(!is_asset_dir_name("01234567-89ab-cdef-0123-456789abcdef_"));
        // A bare UUID with no suffixes is allowed by the regex.
        assert!(is_asset_dir_name("01234567-89ab-cdef-0123-456789abcdef"));
        assert_eq!(
            local_id_from_dir_name("01234567-89ab-cdef-0123-456789abcdef").as_deref(),
            Some("01234567-89ab-cdef-0123-456789abcdef")
        );
        assert_eq!(
            local_id_from_dir_name("01234567-89ab-cdef-0123-456789abcdef_L0_001").as_deref(),
            Some("01234567-89ab-cdef-0123-456789abcdef/L0/001")
        );
    }

    #[test]
    fn safe_file_name_replaces_forbidden_and_strips_dots() {
        assert_eq!(safe_file_name("a/b\\c:d\0e"), "a_b_c_d_e");
        assert_eq!(safe_file_name(".hidden"), "hidden");
        assert_eq!(safe_file_name(".."), "original");
        assert_eq!(safe_file_name(""), "original");
        assert_eq!(safe_file_name("DSC00391.ARW"), "DSC00391.ARW");
    }

    #[test]
    fn cache_path_uses_safe_file_name() {
        let root = Path::new("/tmp/cache");
        let path = cache_path(
            root,
            "01234567-89ab-cdef-0123-456789abcdef/L0/001",
            "DSC00391.ARW",
        );
        assert_eq!(
            path,
            Path::new("/tmp/cache/01234567-89ab-cdef-0123-456789abcdef_L0_001/DSC00391.ARW")
        );
    }

    #[test]
    fn asset_for_path_requires_exact_shape() {
        let root = Path::new("/tmp/cache");
        let dir = "01234567-89ab-cdef-0123-456789abcdef_L0_001";

        // exact root/dir/file
        let p = root.join(dir).join("DSC00391.ARW");
        assert_eq!(
            asset_for_path(root, &p),
            Some((
                "01234567-89ab-cdef-0123-456789abcdef/L0/001".to_string(),
                "DSC00391.ARW".to_string()
            ))
        );

        // wrong root / deeper nesting / sidecars / dotfiles / invalid dir
        assert_eq!(asset_for_path(Path::new("/other"), &p), None);
        assert_eq!(
            asset_for_path(root, &root.join(dir).join("sub").join("DSC00391.ARW")),
            None
        );
        assert_eq!(
            asset_for_path(root, &root.join(dir).join("DSC00391.ARW.rrdata")),
            None
        );
        assert_eq!(asset_for_path(root, &root.join(dir).join("x.rrexif")), None);
        assert_eq!(asset_for_path(root, &root.join(dir).join(".hidden")), None);
        assert_eq!(
            asset_for_path(root, &root.join("not-a-uuid").join("DSC00391.ARW")),
            None
        );
        assert_eq!(asset_for_path(root, Path::new("/tmp/cache")), None);
    }
}
