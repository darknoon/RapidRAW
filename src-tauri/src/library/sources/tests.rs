use super::*;

/// Fake owner: everything under `/cache/apple-photos` is owned by Apple Photos.
fn fake_owner() -> impl Fn(&Path) -> Option<SourceId> {
    |p: &Path| {
        p.to_string_lossy()
            .contains("apple-photos")
            .then_some(SourceId::ApplePhotos)
    }
}

fn fake_owns() -> impl Fn(&Path) -> bool {
    |p: &Path| p.to_string_lossy().contains("apple-photos")
}

#[test]
fn owned_path_is_rejected_for_delete() {
    let paths = vec!["/cache/apple-photos/dir/img.JPG".to_string()];
    let err = reject_owned(&paths, false, fake_owns(), SourceId::ApplePhotos, "delete")
        .expect_err("owned path must be refused");
    assert!(err.contains("read-only"), "{err}");
}

#[test]
fn virtual_copy_is_allowed_only_when_not_whole_stack() {
    let vc = vec!["/cache/apple-photos/dir/img.JPG?vc=abc123".to_string()];
    assert!(reject_owned(&vc, false, fake_owns(), SourceId::ApplePhotos, "delete").is_ok());
    assert!(reject_owned(&vc, true, fake_owns(), SourceId::ApplePhotos, "delete").is_err());
}

#[test]
fn unowned_paths_pass_delete() {
    let paths = vec!["/some/other/folder/img.JPG".to_string()];
    assert!(reject_owned(&paths, false, fake_owns(), SourceId::ApplePhotos, "delete").is_ok());
}

#[test]
fn rename_and_duplicate_are_rejected_for_read_only_sources() {
    let owned = vec!["/cache/apple-photos/dir/img.JPG".to_string()];
    assert!(check_read_only_with(&owned, "rename", fake_owner()).is_err());
    assert!(check_read_only_with(&owned, "make a duplicate", fake_owner()).is_err());
}

#[test]
fn rename_and_duplicate_pass_for_unowned_paths() {
    let unowned = vec!["/some/other/folder/img.JPG".to_string()];
    assert!(check_read_only_with(&unowned, "rename", fake_owner()).is_ok());
    assert!(check_read_only_with(&unowned, "make a duplicate", fake_owner()).is_ok());
}

#[test]
fn immich_paths_are_not_read_only() {
    let owned = vec!["/cache/immich/dir/img.JPG".to_string()];
    let owner = |p: &Path| {
        p.to_string_lossy()
            .contains("immich")
            .then_some(SourceId::Immich)
    };
    assert!(check_read_only_with(&owned, "rename", owner).is_ok());
}

#[test]
fn read_only_message_names_the_source_and_action() {
    assert_eq!(
        read_only_message(SourceId::ApplePhotos, "rename"),
        "Can't rename: images from Apple Photos are read-only in RapidRAW. Copy them to a folder first."
    );
    assert_eq!(
        read_only_message(SourceId::Immich, "delete"),
        "Can't delete: images from Immich are read-only in RapidRAW. Copy them to a folder first."
    );
}

/// The facade futures must be `Send` (Tauri commands require it).
#[allow(dead_code)]
fn _send(a: &AppHandle, p: &Path) {
    fn s<T: Send>(_: &T) {}
    s(&ensure_local(a, p));
    s(&fetch_edits(a, p));
}
