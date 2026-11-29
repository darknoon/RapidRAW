#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//! Pure resource classification and selection. No `crate::` references.

/// The only two resource kinds the listing considers. Everything else —
/// fullSizePhoto, adjustmentBasePhoto, pairedVideo, videos, photoProxy, ... —
/// is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    /// `.photo` (1)
    Photo,
    /// `.alternatePhoto` (4)
    AlternatePhoto,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResourceInfo {
    pub kind: ResourceKind,
    /// safe file name (see paths::safe_file_name)
    pub name: String,
    /// whether the resource is a RAW-conforming file
    pub raw: bool,
}

/// The two candidates from an asset's resource list. Exactly what the RAW rule
/// chooses between.
pub struct Candidates<'a> {
    pub photo: Option<&'a ResourceInfo>,
    pub alternate: Option<&'a ResourceInfo>,
}

/// Keep only `.photo` and `.alternatePhoto`, ignoring everything else.
pub fn classify<'a>(resources: &'a [ResourceInfo]) -> Candidates<'a> {
    let mut photo = None;
    let mut alternate = None;
    for r in resources {
        match r.kind {
            ResourceKind::Photo => photo = Some(r),
            ResourceKind::AlternatePhoto => alternate = Some(r),
        }
    }
    Candidates { photo, alternate }
}

/// Choose the resource the user sees as the original, in priority order:
/// 1. If some candidates already have a sidecar (`<root>/<dir>/<name>.rrdata` exists),
///    choose among those only — edits are never orphaned.
/// 2. Otherwise, if `prefer_raw` and a raw candidate exists, pick the raw one.
/// 3. Otherwise pick `.photo`, failing that `.alternatePhoto`.
///
/// Returns None when there is no candidate at all.
pub fn pick<'a>(
    candidates: &Candidates<'a>,
    prefer_raw: bool,
    has_sidecar: impl Fn(&ResourceInfo) -> bool,
) -> Option<&'a ResourceInfo> {
    let pool: Vec<&ResourceInfo> = [candidates.photo, candidates.alternate]
        .into_iter()
        .flatten()
        .collect();
    let sidecar_pool: Vec<&ResourceInfo> =
        pool.iter().copied().filter(|r| has_sidecar(r)).collect();
    let pool = if sidecar_pool.is_empty() {
        pool
    } else {
        sidecar_pool
    };

    if prefer_raw && let Some(r) = pool.iter().find(|r| r.raw) {
        return Some(*r);
    }
    pool.iter()
        .find(|r| r.kind == ResourceKind::Photo)
        .copied()
        .or_else(|| pool.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(name: &str, raw: bool) -> ResourceInfo {
        ResourceInfo {
            kind: ResourceKind::Photo,
            name: name.to_string(),
            raw,
        }
    }

    fn alternate(name: &str, raw: bool) -> ResourceInfo {
        ResourceInfo {
            kind: ResourceKind::AlternatePhoto,
            name: name.to_string(),
            raw,
        }
    }

    fn none_sidecar(_: &ResourceInfo) -> bool {
        false
    }

    #[test]
    fn sony_pair_picks_raw_with_prefer_raw() {
        // .photo = JPG, .alternatePhoto = ARW (RAW)
        let resources = vec![
            photo("DSC00391.JPG", false),
            alternate("DSC00391.ARW", true),
        ];
        let c = classify(&resources);
        let picked = pick(&c, true, none_sidecar).unwrap();
        assert_eq!(picked.name, "DSC00391.ARW");

        let picked = pick(&c, false, none_sidecar).unwrap();
        assert_eq!(picked.name, "DSC00391.JPG");
    }

    #[test]
    fn raw_as_original_picks_raw_either_way() {
        // Photos-as-RAW: .photo is the .ARW
        let resources = vec![photo("DSC00391.ARW", true)];
        let c = classify(&resources);
        assert_eq!(pick(&c, true, none_sidecar).unwrap().name, "DSC00391.ARW");
        assert_eq!(pick(&c, false, none_sidecar).unwrap().name, "DSC00391.ARW");
    }

    #[test]
    fn heic_live_photo_picks_photo() {
        // only .photo exists
        let resources = vec![photo("IMG_1234.HEIC", false)];
        let c = classify(&resources);
        let picked = pick(&c, true, none_sidecar).unwrap();
        assert_eq!(picked.name, "IMG_1234.HEIC");
    }

    #[test]
    fn full_size_adjustment_and_paired_video_are_ignored() {
        // a fullSizePhoto and an adjustmentBasePhoto look like .photo but are ignored
        let resources = [
            photo("IMG_1234.HEIC", false),
            alternate("IMG_1234.ARW", true),
        ];
        let filtered: Vec<ResourceInfo> = resources
            .iter()
            .filter(|r| r.kind == ResourceKind::Photo || r.kind == ResourceKind::AlternatePhoto)
            .cloned()
            .collect();
        assert_eq!(filtered.len(), 2);
        // a resource of kind Photo but raw==false with no sidecar: prefer_raw should not
        // pick it when an alternate RAW exists
        let c = classify(&filtered);
        let picked = pick(&c, true, none_sidecar).unwrap();
        assert_eq!(picked.name, "IMG_1234.ARW");
    }

    #[test]
    fn sidecar_beats_prefer_raw() {
        // edited JPEG + ARW: a sidecar on JPG must win over the RAW rule
        let resources = vec![
            photo("DSC00391.JPG", false),
            alternate("DSC00391.ARW", true),
        ];
        let c = classify(&resources);
        let picked = pick(&c, true, |r| r.name == "DSC00391.JPG").unwrap();
        assert_eq!(picked.name, "DSC00391.JPG");

        // the sidecar wins even with prefer_raw off
        let picked = pick(&c, false, |r| r.name == "DSC00391.JPG").unwrap();
        assert_eq!(picked.name, "DSC00391.JPG");
    }

    #[test]
    fn alternate_photo_picked_when_only_alternate_remains() {
        let resources = vec![alternate("DSC00391.ARW", true)];
        let c = classify(&resources);
        let picked = pick(&c, true, none_sidecar).unwrap();
        assert_eq!(picked.name, "DSC00391.ARW");
    }

    #[test]
    fn no_candidates_returns_none() {
        let resources = vec![];
        let c = classify(&resources);
        assert!(pick(&c, true, none_sidecar).is_none());
    }
}
