//! PhotoKit layer for the Apple Photos source. Every objc2 call lives here.
//!
//! The pure modules (paths, filter, pick, index, cache) stay free of PhotoKit.

//! Every function body runs inside `objc2::rc::autoreleasepool`. Every
//! function except `authorization_status` and `request_access_blocking`
//! returns `Err(KitError::NotAuthorized(..))` — before any other PhotoKit
//! call — unless the current status is Authorized or Limited.
//!
//! `request_access_blocking` is the ONLY function that calls
//! `requestAuthorization`; it is called by the explicit request-access
//! command and nothing else. Nothing here ever calls `performChanges`, and
//! no write access is ever used.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use block2::RcBlock;
use chrono::{Datelike, Local, TimeZone};
use objc2::AllocAnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSImageCompressionFactor};
use objc2_core_foundation::CGSize;
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSError, NSNumber, NSPredicate, NSSortDescriptor, NSString,
    NSUInteger, NSURL,
};
use objc2_photos::{
    PHAccessLevel, PHAsset, PHAssetCollection, PHAssetCollectionSubtype, PHAssetCollectionType,
    PHAssetResource, PHAssetResourceManager, PHAssetResourceRequestOptions, PHAssetResourceType,
    PHAuthorizationStatus, PHCollection, PHCollectionList, PHFetchOptions, PHFetchResult,
    PHImageContentMode, PHImageErrorKey, PHImageManager, PHImageRequestOptions,
    PHImageRequestOptionsDeliveryMode, PHImageRequestOptionsResizeMode,
    PHImageRequestOptionsVersion, PHPhotoLibrary,
};
use objc2_uniform_type_identifiers::{UTType, UTTypeRAWImage};

use super::filter::{Filter, RECENT_LIMIT, SmartAlbum, month_bounds};
use super::index::AssetRow;
use super::paths;
use super::pick::{ResourceInfo, ResourceKind};

/// Authorization status from `PHPhotoLibrary::authorizationStatusForAccessLevel`.
/// Never prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Limited,
}

impl From<PHAuthorizationStatus> for Auth {
    fn from(s: PHAuthorizationStatus) -> Self {
        match s {
            PHAuthorizationStatus::Authorized => Auth::Authorized,
            PHAuthorizationStatus::Limited => Auth::Limited,
            PHAuthorizationStatus::Restricted => Auth::Restricted,
            PHAuthorizationStatus::Denied => Auth::Denied,
            _ => Auth::NotDetermined,
        }
    }
}

/// Result of the PhotoKit layer. [`KitError::user_message`] maps this to a
/// string meant for the frontend; [`KitError::needs_network`] distinguishes
/// code 3164 (iCloud resource without network) from other errors so the
/// caller can show a "turn on network" hint instead of a generic error.
#[derive(Debug, Clone, PartialEq)]
pub enum KitError {
    NotAuthorized(Auth),
    NotFound(String),
    Photos { domain: String, code: isize },
    Timeout,
    Io(String),
}

impl KitError {
    /// Code 3164: resource not downloaded from iCloud and the network is off.
    pub fn needs_network(&self) -> bool {
        matches!(self, KitError::Photos { code: 3164, .. })
    }

    pub fn user_message(&self) -> String {
        match self {
            KitError::NotAuthorized(auth) => match auth {
                Auth::NotDetermined => "Apple Photos access has not been requested".to_string(),
                Auth::Restricted => "Apple Photos access is restricted".to_string(),
                Auth::Denied => "Apple Photos access was denied".to_string(),
                Auth::Authorized | Auth::Limited => {
                    "Apple Photos access is unavailable".to_string()
                }
            },
            KitError::NotFound(_) => "Photo not found in Apple Photos".to_string(),
            KitError::Photos { code: 3164, .. } => {
                "Not downloaded from iCloud and the network is off".to_string()
            }
            KitError::Photos { code: 3169, .. } => {
                "Couldn't download from iCloud (network error)".to_string()
            }
            KitError::Photos { code: 3305, .. } => {
                "Not enough disk space to download the original".to_string()
            }
            KitError::Photos { code: 3303, .. } => "The original is missing in Photos".to_string(),
            KitError::Photos { code: 3311, .. } => {
                "RapidRAW no longer has access to Photos".to_string()
            }
            KitError::Photos { code: 3072, .. } => "Cancelled".to_string(),
            KitError::Photos { domain, code } => {
                format!("Couldn't download from iCloud ({domain} {code})")
            }
            KitError::Timeout => "Timed out while downloading the original".to_string(),
            KitError::Io(msg) => format!("Couldn't write the original file ({msg})"),
        }
    }
}

/// A smart album count reported by [`collections`].
#[derive(Debug, Clone, PartialEq)]
pub struct SmartAlbumCount {
    pub subtype: isize,
    pub title: String,
    pub count: usize,
}

/// One album in the top-level user collections tree.
#[derive(Debug, Clone, PartialEq)]
pub struct KitAlbum {
    /// PHAssetCollection localIdentifier — the id embedded in album ids.
    pub id: String,
    pub name: String,
    /// estimatedAssetCount, None when PhotoKit reports an unknown count.
    pub count: Option<u32>,
}

/// A node in the top-level user collections tree. Folders are tree expansion
/// fodder; they are never listed (the frontend never asks for images under a
/// folder id).
#[derive(Debug, Clone, PartialEq)]
pub enum KitNode {
    Folder {
        id: String,
        name: String,
        children: Vec<KitNode>,
    },
    Album(KitAlbum),
}

/// The top-level user collections tree shape, reported by [`collections`].
#[derive(Debug, Clone, PartialEq)]
pub struct KitCollections {
    pub folders: usize,
    /// leaf album count (user + smart albums, any type)
    pub albums: usize,
    /// Σ estimatedAssetCount over leaf albums
    pub estimated_assets: usize,
    /// shared albums (type Album, subtype AlbumCloudShared)
    pub shared: usize,
    /// exact image counts for the two smart albums RapidRAW uses
    pub smart: Vec<SmartAlbumCount>,
    /// the full tree (folders + albums); folders nest, albums are leaves
    pub tree: Vec<KitNode>,
    /// the shared albums (type Album, subtype AlbumCloudShared), flat list
    pub shared_albums: Vec<KitAlbum>,
}

// ---------------------------------------------------------------------
// auth
// ---------------------------------------------------------------------

/// Current authorization status. Never prompts.
pub fn authorization_status() -> Auth {
    autoreleasepool(|_| {
        Auth::from(unsafe {
            PHPhotoLibrary::authorizationStatusForAccessLevel(PHAccessLevel::ReadWrite)
        })
    })
}

/// Prompts the user for Photos access (ReadWrite) and blocks until Photos
/// reports a status. Only the explicit request-access command may call this.
pub fn request_access_blocking() -> Auth {
    autoreleasepool(|_| {
        // Photos runs (and later releases) this handler on its own queue, so the block may
        // only capture Send state: a channel, never Rc/RefCell.
        let (tx, rx) = std::sync::mpsc::channel::<Auth>();
        let handler = RcBlock::new(move |status: PHAuthorizationStatus| {
            let _ = tx.send(Auth::from(status));
        });
        unsafe {
            PHPhotoLibrary::requestAuthorizationForAccessLevel_handler(
                PHAccessLevel::ReadWrite,
                &handler,
            );
        }
        // If the prompt is still up after the timeout, report the current status; the UI
        // re-checks on window focus, so a later answer is still picked up.
        rx.recv_timeout(Duration::from_secs(120))
            .unwrap_or_else(|_| authorization_status())
    })
}

fn guard() -> Result<(), KitError> {
    match authorization_status() {
        Auth::Authorized | Auth::Limited => Ok(()),
        other => Err(KitError::NotAuthorized(other)),
    }
}

// ---------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------
/// RAW flag from the resource's UTI (macOS 10.15+). `PHAssetResource.contentType` is macOS 26+ only.
fn resource_is_raw(r: &PHAssetResource, raw_ut: &UTType) -> bool {
    #[allow(deprecated)]
    let uti = unsafe { r.uniformTypeIdentifier() };
    UTType::typeWithIdentifier(&uti).is_some_and(|t| t.conformsToType(raw_ut))
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn sort_opts(key: &str, ascending: bool) -> Retained<PHFetchOptions> {
    unsafe {
        let o = PHFetchOptions::new();
        let sd = NSSortDescriptor::sortDescriptorWithKey_ascending(Some(&ns(key)), ascending);
        o.setSortDescriptors(Some(&NSArray::from_retained_slice(&[sd])));
        o
    }
}

fn predicate(fmt: &str, args: &[&AnyObject]) -> Retained<NSPredicate> {
    let arr: Retained<NSArray<AnyObject>> = NSArray::from_slice(args);
    unsafe { NSPredicate::predicateWithFormat_argumentArray(&ns(fmt), Some(&arr)) }
}

fn images_predicate() -> Retained<NSPredicate> {
    predicate("mediaType == %@", &[NSNumber::new_isize(1).as_ref()])
}

fn date(secs: f64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(secs)
}

fn created_secs(a: &PHAsset) -> Option<i64> {
    unsafe { a.creationDate() }.map(|d| d.timeIntervalSince1970() as i64)
}

fn modified_secs(a: &PHAsset) -> Option<i64> {
    unsafe { a.modificationDate() }.map(|d| d.timeIntervalSince1970() as i64)
}

fn local_ym(secs: i64) -> (i32, u32) {
    let d = Local.timestamp_opt(secs, 0).single().unwrap();
    (d.year(), d.month())
}

fn rows_from_fetch(fr: &Retained<PHFetchResult<PHAsset>>) -> Vec<AssetRow> {
    unsafe {
        let n = fr.count();
        (0..n)
            .map(|i| {
                let a = fr.objectAtIndex(i);
                AssetRow {
                    local_id: a.localIdentifier().to_string(),
                    created: created_secs(&a),
                    modified: modified_secs(&a),
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------
// fetch
// ---------------------------------------------------------------------

/// List images for `f`, sorted by creationDate, newest first.
/// `recent` is capped at RECENT_LIMIT entries.
pub fn fetch_assets(f: &Filter) -> Result<Vec<AssetRow>, KitError> {
    guard()?;
    autoreleasepool(|_| {
        let rows = match f {
            Filter::Recent => {
                let o = sort_opts("creationDate", false);
                unsafe { o.setPredicate(Some(&images_predicate())) };
                unsafe { o.setFetchLimit(RECENT_LIMIT) };
                rows_from_fetch(&unsafe { PHAsset::fetchAssetsWithOptions(Some(&o)) })
            }
            Filter::Month { year, month } => {
                let (start, end) = month_bounds(&Local, *year, *month);
                let o = sort_opts("creationDate", false);
                unsafe {
                    o.setPredicate(Some(&predicate(
                        "creationDate >= %@ AND creationDate < %@ AND mediaType == 1",
                        &[
                            date(start.timestamp() as f64).as_ref(),
                            date(end.timestamp() as f64).as_ref(),
                        ],
                    )))
                };
                rows_from_fetch(&unsafe { PHAsset::fetchAssetsWithOptions(Some(&o)) })
            }
            Filter::Album(id) => {
                let ids = NSArray::from_retained_slice(&[ns(id)]);
                let fr = unsafe {
                    PHAssetCollection::fetchAssetCollectionsWithLocalIdentifiers_options(&ids, None)
                };
                let Some(ac) = (unsafe { fr.firstObject() }) else {
                    return Err(KitError::NotFound(id.clone()));
                };
                fetch_album_rows(&ac)?
            }
            Filter::Smart(s) => {
                let subtype = match s {
                    SmartAlbum::Favorites => PHAssetCollectionSubtype::SmartAlbumFavorites,
                    SmartAlbum::Raw => PHAssetCollectionSubtype::SmartAlbumRAW,
                };
                let fr = unsafe {
                    PHAssetCollection::fetchAssetCollectionsWithType_subtype_options(
                        PHAssetCollectionType::SmartAlbum,
                        subtype,
                        None,
                    )
                };
                let Some(ac) = (unsafe { fr.firstObject() }) else {
                    return Err(KitError::NotFound(format!("smart album {s:?}")));
                };
                fetch_album_rows(&ac)?
            }
        };
        Ok(rows)
    })
}

fn fetch_album_rows(ac: &PHAssetCollection) -> Result<Vec<AssetRow>, KitError> {
    unsafe {
        let o = sort_opts("creationDate", false);
        o.setPredicate(Some(&images_predicate()));
        let fr = PHAsset::fetchAssetsInAssetCollection_options(ac, Some(&o));
        Ok(rows_from_fetch(&fr))
    }
}

// ---------------------------------------------------------------------
// timeline
// ---------------------------------------------------------------------

/// (year, month, image count) per local month, ascending by time.
///
/// One fetch — images only (`mediaType == 1`), sorted by creationDate —
/// enumerated with `enumerateObjectsUsingBlock` through a local-month
/// counter. Months with no images are skipped.
pub fn timeline_months() -> Result<Vec<(i32, u32, usize)>, KitError> {
    guard()?;
    autoreleasepool(|_| {
        let o = sort_opts("creationDate", false);
        unsafe { o.setPredicate(Some(&images_predicate())) };
        let fr = unsafe { PHAsset::fetchAssetsWithOptions(Some(&o)) };
        let map: Rc<RefCell<BTreeMap<(i32, u32), usize>>> = Rc::new(RefCell::new(BTreeMap::new()));
        let m = map.clone();
        let blk = RcBlock::new(
            move |obj: NonNull<PHAsset>, _idx: NSUInteger, _stop: NonNull<Bool>| {
                if let Some(s) = created_secs(unsafe { obj.as_ref() }) {
                    *m.borrow_mut().entry(local_ym(s)).or_default() += 1;
                }
            },
        );
        unsafe { fr.enumerateObjectsUsingBlock(&blk) };
        let months = map
            .borrow()
            .iter()
            .map(|((y, mo), n)| (*y, *mo, *n))
            .collect();
        Ok(months)
    })
}

// ---------------------------------------------------------------------
// collections
// ---------------------------------------------------------------------

fn walk_fast(c: &Retained<PHCollection>, folders: &mut usize, albums: &mut usize, est: &mut usize) {
    unsafe {
        if let Some(list) = c.downcast_ref::<PHCollectionList>() {
            *folders += 1;
            let kids = PHCollection::fetchCollectionsInCollectionList_options(list, None);
            for i in 0..kids.count() {
                walk_fast(&kids.objectAtIndex(i), folders, albums, est);
            }
        } else if let Some(ac) = c.downcast_ref::<PHAssetCollection>() {
            *albums += 1;
            let e = ac.estimatedAssetCount();
            // NSNotFound (NSIntegerMax) = "can't estimate quickly"; guard usize::MAX too
            if e != isize::MAX as usize && e != usize::MAX {
                *est = est.saturating_add(e);
            }
        }
    }
}

/// `estimatedAssetCount` reports `isize::MAX as usize` when unknown.
fn estimated_count(ac: &PHAssetCollection) -> Option<u32> {
    let est = unsafe { ac.estimatedAssetCount() };
    if est == isize::MAX as usize {
        None
    } else {
        Some(est as u32)
    }
}

fn walk_tree(c: &Retained<PHCollection>, out: &mut Vec<KitNode>) {
    unsafe {
        if let Some(list) = c.downcast_ref::<PHCollectionList>() {
            let kids = PHCollection::fetchCollectionsInCollectionList_options(list, None);
            let mut children = Vec::new();
            for i in 0..kids.count() {
                walk_tree(&kids.objectAtIndex(i), &mut children);
            }
            out.push(KitNode::Folder {
                id: c.localIdentifier().to_string(),
                name: c
                    .localizedTitle()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                children,
            });
        } else if let Some(ac) = c.downcast_ref::<PHAssetCollection>() {
            out.push(KitNode::Album(KitAlbum {
                id: ac.localIdentifier().to_string(),
                name: ac
                    .localizedTitle()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                count: estimated_count(ac),
            }));
        }
    }
}

/// Top-level user collections tree (estimatedAssetCount), shared albums
/// (exact count), and the two smart albums (exact image counts).
pub fn collections() -> Result<KitCollections, KitError> {
    guard()?;
    autoreleasepool(|_| {
        let mut folders = 0usize;
        let mut albums = 0usize;
        let mut est = 0usize;
        let top = unsafe { PHCollection::fetchTopLevelUserCollectionsWithOptions(None) };
        let top_n = unsafe { top.count() };
        for i in 0..top_n {
            walk_fast(
                &unsafe { top.objectAtIndex(i) },
                &mut folders,
                &mut albums,
                &mut est,
            );
        }
        let mut tree = Vec::new();
        for i in 0..top_n {
            walk_tree(&unsafe { top.objectAtIndex(i) }, &mut tree);
        }
        let shared_fr = unsafe {
            PHAssetCollection::fetchAssetCollectionsWithType_subtype_options(
                PHAssetCollectionType::Album,
                PHAssetCollectionSubtype::AlbumCloudShared,
                None,
            )
        };
        let mut shared_albums = Vec::new();
        let shared_n = unsafe { shared_fr.count() };
        for i in 0..shared_n {
            let ac = unsafe { shared_fr.objectAtIndex(i) };
            shared_albums.push(KitAlbum {
                id: unsafe { ac.localIdentifier() }.to_string(),
                name: unsafe { ac.localizedTitle() }
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                count: estimated_count(&ac),
            });
        }
        let shared = shared_albums.len();
        let mut smart = Vec::new();
        for subtype in [
            PHAssetCollectionSubtype::SmartAlbumFavorites,
            PHAssetCollectionSubtype::SmartAlbumRAW,
        ] {
            let fr = unsafe {
                PHAssetCollection::fetchAssetCollectionsWithType_subtype_options(
                    PHAssetCollectionType::SmartAlbum,
                    subtype,
                    None,
                )
            };
            if let Some(ac) = unsafe { fr.firstObject() } {
                let o = sort_opts("creationDate", false);
                unsafe { o.setPredicate(Some(&images_predicate())) };
                let count =
                    unsafe { PHAsset::fetchAssetsInAssetCollection_options(&ac, Some(&o)).count() };
                let title = unsafe { ac.localizedTitle() }
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                smart.push(SmartAlbumCount {
                    subtype: subtype.0,
                    title,
                    count,
                });
            }
        }
        Ok(KitCollections {
            folders,
            albums,
            estimated_assets: est,
            shared,
            smart,
            tree,
            shared_albums,
        })
    })
}

// ---------------------------------------------------------------------
// resources
// ---------------------------------------------------------------------

/// One asset's usable resources (.photo / .alternatePhoto), in PHAssetResource
/// order. Never prompts; returns an empty vec on any failure (not found, or a
/// fetch error) — the index stays consistent because an empty vec is the same
/// "nothing to pick" state as a missing entry.
fn resources_one(id: &str) -> (String, Vec<ResourceInfo>) {
    let ids = NSArray::from_retained_slice(&[ns(id)]);
    let fr = unsafe { PHAsset::fetchAssetsWithLocalIdentifiers_options(&ids, None) };
    let Some(asset) = (unsafe { fr.firstObject() }) else {
        return (id.to_string(), vec![]);
    };
    let res = unsafe { PHAssetResource::assetResourcesForAsset(&asset) };
    let raw_ut: &UTType = unsafe { UTTypeRAWImage };
    let mut out = Vec::new();
    for i in 0..res.count() {
        let r = res.objectAtIndex(i);
        let kind = match unsafe { r.r#type() } {
            PHAssetResourceType::Photo => ResourceKind::Photo,
            PHAssetResourceType::AlternatePhoto => ResourceKind::AlternatePhoto,
            _ => continue,
        };
        let name = paths::safe_file_name(&unsafe { r.originalFilename() }.to_string());
        let raw = resource_is_raw(&r, raw_ut);
        out.push(ResourceInfo { kind, name, raw });
    }
    (id.to_string(), out)
}

/// Return the usable resources for each id (one entry per id, in id order).
/// `threads > 1` fans the per-asset fetches out across threads; output is
/// identical regardless of thread count.
pub fn resources(
    local_ids: &[String],
    threads: usize,
) -> Result<Vec<(String, Vec<ResourceInfo>)>, KitError> {
    guard()?;
    autoreleasepool(|_| {
        let n = threads.max(1);
        let mut slots: Vec<Option<(String, Vec<ResourceInfo>)>> =
            (0..local_ids.len()).map(|_| None).collect();
        if n == 1 {
            for (i, id) in local_ids.iter().enumerate() {
                slots[i] = Some(autoreleasepool(|_| resources_one(id)));
            }
        } else {
            let mut chunks: Vec<Vec<(usize, String)>> = (0..n).map(|_| Vec::new()).collect();
            for (i, id) in local_ids.iter().enumerate() {
                chunks[i % n].push((i, id.clone()));
            }
            let mut handles = Vec::new();
            for chunk in chunks.into_iter().filter(|c| !c.is_empty()) {
                handles.push(std::thread::spawn(move || {
                    chunk
                        .into_iter()
                        .map(|(i, id)| (i, autoreleasepool(|_| resources_one(&id))))
                        .collect::<Vec<_>>()
                }));
            }
            let mut failed = false;
            for h in handles {
                match h.join() {
                    Ok(rows) => {
                        for (i, row) in rows {
                            slots[i] = Some(row);
                        }
                    }
                    Err(_) => failed = true,
                }
            }
            if failed {
                return Err(KitError::Io("resources worker panicked".into()));
            }
        }
        Ok(slots
            .into_iter()
            .map(|s| s.expect("every slot filled"))
            .collect())
    })
}

// ---------------------------------------------------------------------
// thumbnails
// ---------------------------------------------------------------------

/// NSImage -> CGImage -> NSBitmapImageRep -> JPEG bytes (AppKit, OK off the
/// main thread).
fn nsimage_to_jpeg(img: &NSImage, quality: f64) -> Option<Vec<u8>> {
    unsafe {
        let cg = img.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
        let q = NSNumber::new_f64(quality);
        let props =
            NSDictionary::from_slices(&[NSImageCompressionFactor], &[q.as_ref() as &AnyObject]);
        let data = rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &props)?;
        Some(data.to_vec())
    }
}

/// Extract (domain, code) from an info dictionary's PHImageErrorKey.
fn extract_error(info: *mut NSDictionary) -> Option<(String, isize)> {
    let info = unsafe { info.as_ref() }?;
    let k: &AnyObject = unsafe { PHImageErrorKey.as_ref() };
    let err = info
        .objectForKey(k)
        .and_then(|o| o.downcast::<NSError>().ok())?;
    let domain = err.domain().to_string();
    let code = err.code();
    Some((domain, code))
}

/// JPEG thumbnail (≤ max_px) for a single asset. Never blocks the main thread;
/// call from a worker.
pub fn thumbnail_jpeg(
    local_id: &str,
    max_px: u32,
    network: bool,
    quality: f64,
) -> Result<Vec<u8>, KitError> {
    guard()?;
    autoreleasepool(|_| {
        let ids = NSArray::from_retained_slice(&[ns(local_id)]);
        let fr = unsafe { PHAsset::fetchAssetsWithLocalIdentifiers_options(&ids, None) };
        let Some(asset) = (unsafe { fr.firstObject() }) else {
            return Err(KitError::NotFound(local_id.to_string()));
        };
        let mgr = unsafe { PHImageManager::defaultManager() };
        let opts = unsafe { PHImageRequestOptions::new() };
        unsafe { opts.setSynchronous(true) };
        unsafe { opts.setDeliveryMode(PHImageRequestOptionsDeliveryMode::HighQualityFormat) };
        unsafe { opts.setResizeMode(PHImageRequestOptionsResizeMode::Fast) };
        // Render the unadjusted original: RapidRAW edits the original, not Photos' edit.
        unsafe { opts.setVersion(PHImageRequestOptionsVersion::Unadjusted) };
        unsafe { opts.setNetworkAccessAllowed(network) };
        type Slot =
            Rc<std::cell::RefCell<Vec<(Option<Retained<NSImage>>, Option<(String, isize)>)>>>;
        let slot: Slot = Rc::new(std::cell::RefCell::new(Vec::new()));
        let s2 = slot.clone();
        let blk = RcBlock::new(move |img: *mut NSImage, info: *mut NSDictionary| {
            let img = unsafe { Retained::retain(img) };
            let err = extract_error(info);
            s2.borrow_mut().push((img, err));
        });
        let px = max_px as f64;
        unsafe {
            mgr.requestImageForAsset_targetSize_contentMode_options_resultHandler(
                &asset,
                CGSize::new(px, px),
                PHImageContentMode::AspectFit,
                Some(&opts),
                &blk,
            );
        }
        let (image, err) = slot.borrow_mut().pop().unwrap_or((None, None));
        if let Some(img) = image {
            if let Some(bytes) = nsimage_to_jpeg(&img, quality) {
                return Ok(bytes);
            }
            return Err(KitError::Photos {
                domain: "Photos".to_string(),
                code: -1,
            });
        }
        if let Some((domain, code)) = err {
            return Err(KitError::Photos { domain, code });
        }
        Err(KitError::NotFound(local_id.to_string()))
    })
}

// ---------------------------------------------------------------------
// materialize
// ---------------------------------------------------------------------

/// Write the named resource for an asset to `dest`. If `dest` already exists,
/// this is a cache hit: return its byte size without touching PhotoKit.
/// Progress is reported through `progress` (at most 100 updates). On failure a
/// partial `dest` is removed.
pub fn materialize(
    local_id: &str,
    file_name: &str,
    dest: &Path,
    timeout: Duration,
    progress: Arc<dyn Fn(f64) + Send + Sync>,
) -> Result<u64, KitError> {
    guard()?;
    if dest.exists() {
        return std::fs::metadata(dest)
            .map(|m| m.len())
            .map_err(|e| KitError::Io(e.to_string()));
    }
    autoreleasepool(|_| {
        let ids = NSArray::from_retained_slice(&[ns(local_id)]);
        let fr = unsafe { PHAsset::fetchAssetsWithLocalIdentifiers_options(&ids, None) };
        let Some(asset) = (unsafe { fr.firstObject() }) else {
            return Err(KitError::NotFound(local_id.to_string()));
        };
        let res = unsafe { PHAssetResource::assetResourcesForAsset(&asset) };
        let mut picked: Option<Retained<PHAssetResource>> = None;
        for i in 0..res.count() {
            let r = res.objectAtIndex(i);
            match unsafe { r.r#type() } {
                PHAssetResourceType::Photo | PHAssetResourceType::AlternatePhoto => {}
                _ => continue,
            }
            let name = paths::safe_file_name(&unsafe { r.originalFilename() }.to_string());
            if name == file_name {
                picked = Some(r);
                break;
            }
        }
        let Some(resource) = picked else {
            return Err(KitError::NotFound(format!("{local_id}/{file_name}")));
        };

        let mgr = unsafe { PHAssetResourceManager::defaultManager() };
        let opts = unsafe { PHAssetResourceRequestOptions::new() };
        unsafe { opts.setNetworkAccessAllowed(true) };
        let last_pct = std::sync::atomic::AtomicU32::new(0);
        let p2 = progress.clone();
        let progress_blk = RcBlock::new(move |p: f64| {
            let pct = (p.clamp(0.0, 1.0) * 100.0) as u32;
            if pct > last_pct.fetch_max(pct, std::sync::atomic::Ordering::Relaxed) {
                p2(p);
            }
        });
        unsafe { opts.setProgressHandler(RcBlock::as_ptr(&progress_blk)) };
        let (tx, rx) = std::sync::mpsc::channel();
        let done_blk = RcBlock::new(move |e: *mut NSError| {
            let err = unsafe { e.as_ref() }.map(|err| {
                let domain = err.domain().to_string();
                let code = err.code();
                (domain, code)
            });
            let _ = tx.send(err);
        });
        let file_url = NSURL::fileURLWithPath(&ns(dest.to_str().unwrap_or("")));
        unsafe {
            mgr.writeDataForAssetResource_toFile_options_completionHandler(
                &resource,
                &file_url,
                Some(&opts),
                &done_blk,
            );
        }
        match rx.recv_timeout(timeout) {
            Ok(Some((domain, code))) => {
                let _ = std::fs::remove_file(dest);
                Err(KitError::Photos { domain, code })
            }
            Ok(None) => match std::fs::metadata(dest) {
                Ok(m) => Ok(m.len()),
                Err(e) => Err(KitError::Io(e.to_string())),
            },
            Err(_) => {
                let _ = std::fs::remove_file(dest);
                Err(KitError::Timeout)
            }
        }
    })
}
