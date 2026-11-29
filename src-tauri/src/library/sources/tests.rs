use super::*;

fn fake_owns() -> impl Fn(&Path) -> bool {
    |p: &Path| p.to_string_lossy().contains("fake-readonly")
}

#[test]
fn owned_path_is_rejected_for_delete() {
    let paths = vec!["/cache/fake-readonly/dir/img.JPG".to_string()];
    let err = reject_owned(&paths, false, fake_owns(), SourceId::Immich, "delete")
        .expect_err("owned path must be refused");
    assert!(err.contains("read-only"), "{err}");
}

#[test]
fn virtual_copy_is_allowed_only_when_not_whole_stack() {
    let vc = vec!["/cache/fake-readonly/dir/img.JPG?vc=abc123".to_string()];
    assert!(reject_owned(&vc, false, fake_owns(), SourceId::Immich, "delete").is_ok());
    assert!(reject_owned(&vc, true, fake_owns(), SourceId::Immich, "delete").is_err());
}

#[test]
fn unowned_paths_pass_delete() {
    let paths = vec!["/some/other/folder/img.JPG".to_string()];
    assert!(reject_owned(&paths, false, fake_owns(), SourceId::Immich, "delete").is_ok());
}

#[test]
fn immich_paths_pass_read_only_check() {
    // Immich is not a read-only source, so no path owned by it is refused.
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
        read_only_message(SourceId::Immich, "rename"),
        "Can't rename: images from Immich are read-only in RapidRAW. Copy them to a folder first."
    );
}

/// The facade futures must be `Send` (Tauri commands require it).
#[allow(dead_code)]
fn _send(a: &AppHandle, p: &Path) {
    fn s<T: Send>(_: &T) {}
    s(&ensure_local(a, p));
    s(&fetch_edits(a, p));
}
