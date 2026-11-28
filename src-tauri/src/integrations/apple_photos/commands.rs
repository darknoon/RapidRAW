use serde::Serialize;
use tauri::AppHandle;

#[cfg(target_os = "macos")]
use super::listing;
#[cfg(target_os = "macos")]
use super::photokit;

use crate::library::listing::ImageFile;

use super::cache_root;

#[cfg(not(target_os = "macos"))]
const UNAVAILABLE: &str = "Apple Photos is only available on macOS";

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum PhotosAuthorization {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Limited,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePhotosStatus {
    pub available: bool,
    pub authorization: PhotosAuthorization,
    pub cache_root: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMonth {
    pub id: String,    // apple-photos:month:YYYY-MM
    pub month: String, // YYYY-MM
    pub count: u32,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum AlbumKind {
    User,
    Shared,
    Smart,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumInfo {
    pub id: String, // full album id
    pub name: String,
    pub count: Option<u32>,
    pub kind: AlbumKind,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CollectionNode {
    Album(AlbumInfo),
    Folder {
        id: String,
        name: String,
        children: Vec<CollectionNode>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collections {
    pub smart_albums: Vec<AlbumInfo>,
    pub albums: Vec<CollectionNode>,
    pub shared_albums: Vec<AlbumInfo>,
}

#[tauri::command]
pub async fn apple_photos_status(app_handle: AppHandle) -> ApplePhotosStatus {
    let cache_root = cache_root(&app_handle)
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    #[cfg(target_os = "macos")]
    {
        // Never prompts; available regardless of authorization status.
        let authorization = match photokit::authorization_status() {
            photokit::Auth::NotDetermined => PhotosAuthorization::NotDetermined,
            photokit::Auth::Restricted => PhotosAuthorization::Restricted,
            photokit::Auth::Denied => PhotosAuthorization::Denied,
            photokit::Auth::Authorized => PhotosAuthorization::Authorized,
            photokit::Auth::Limited => PhotosAuthorization::Limited,
        };
        ApplePhotosStatus {
            available: true,
            authorization,
            cache_root,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        ApplePhotosStatus {
            available: false,
            authorization: PhotosAuthorization::NotDetermined,
            cache_root,
        }
    }
}

#[tauri::command]
pub async fn apple_photos_request_access() -> Result<PhotosAuthorization, String> {
    #[cfg(target_os = "macos")]
    {
        // Prompt only when never determined; anything else is a no-op read.
        let auth = photokit::authorization_status();
        let auth = if auth == photokit::Auth::NotDetermined {
            tauri::async_runtime::spawn_blocking(photokit::request_access_blocking)
                .await
                .map_err(|e| e.to_string())?
        } else {
            auth
        };
        Ok(match auth {
            photokit::Auth::NotDetermined => PhotosAuthorization::NotDetermined,
            photokit::Auth::Restricted => PhotosAuthorization::Restricted,
            photokit::Auth::Denied => PhotosAuthorization::Denied,
            photokit::Auth::Authorized => PhotosAuthorization::Authorized,
            photokit::Auth::Limited => PhotosAuthorization::Limited,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(UNAVAILABLE.to_string())
    }
}

#[tauri::command]
pub async fn apple_photos_open_privacy_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Photos")
            .status()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(UNAVAILABLE.to_string())
    }
}

#[tauri::command]
pub async fn apple_photos_timeline() -> Result<Vec<TimelineMonth>, String> {
    #[cfg(target_os = "macos")]
    {
        let months = tauri::async_runtime::spawn_blocking(photokit::timeline_months)
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.user_message())?;
        Ok(timeline_months_newest_first(months))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(UNAVAILABLE.to_string())
    }
}

#[cfg(target_os = "macos")]
fn map_node(node: &super::photokit::KitNode) -> CollectionNode {
    match node {
        super::photokit::KitNode::Folder { id, name, children } => CollectionNode::Folder {
            id: format!("apple-photos:folder:{id}"),
            name: name.clone(),
            children: children.iter().map(map_node).collect(),
        },
        super::photokit::KitNode::Album(album) => CollectionNode::Album(AlbumInfo {
            id: format!("apple-photos:album:{}", album.id),
            name: album.name.clone(),
            count: album.count,
            kind: AlbumKind::User,
        }),
    }
}

#[tauri::command]
pub async fn apple_photos_list_collections() -> Result<Collections, String> {
    #[cfg(target_os = "macos")]
    {
        let kit = tauri::async_runtime::spawn_blocking(photokit::collections)
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.user_message())?;
        let mut smart_albums = Vec::new();
        for s in &kit.smart {
            let (id, name) = if s.subtype == 203 {
                ("apple-photos:smart:favorites", s.title.clone())
            } else {
                ("apple-photos:smart:raw", s.title.clone())
            };
            smart_albums.push(AlbumInfo {
                id: id.to_string(),
                name,
                count: Some(s.count as u32),
                kind: AlbumKind::Smart,
            });
        }
        let shared_albums = kit
            .shared_albums
            .iter()
            .map(|a| AlbumInfo {
                id: format!("apple-photos:album:{}", a.id),
                name: a.name.clone(),
                count: a.count,
                kind: AlbumKind::Shared,
            })
            .collect();
        Ok(Collections {
            smart_albums,
            albums: kit.tree.iter().map(map_node).collect(),
            shared_albums,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(UNAVAILABLE.to_string())
    }
}

#[tauri::command]
pub async fn apple_photos_get_images(
    album_id: String,
    app_handle: AppHandle,
) -> Result<Vec<ImageFile>, String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || listing::get_images(&app_handle, &album_id))
            .await
            .map_err(|e| format!("Task failed: {}", e))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (album_id, app_handle);
        Err(UNAVAILABLE.to_string())
    }
}

/// Map ascending `(year, month, count)` from PhotoKit to newest-first
/// Newest-first `TimelineMonth`s.
fn timeline_months_newest_first(months: Vec<(i32, u32, usize)>) -> Vec<TimelineMonth> {
    months
        .into_iter()
        .rev()
        .map(|(y, m, count)| TimelineMonth {
            id: format!("apple-photos:month:{y:04}-{m:02}"),
            month: format!("{y:04}-{m:02}"),
            count: count as u32,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::timeline_months_newest_first;

    #[test]
    fn timeline_months_come_newest_first() {
        let months = timeline_months_newest_first(vec![(2024, 1, 3), (2024, 6, 5), (2025, 1, 2)]);
        let months: Vec<_> = months.into_iter().map(|m| m.month).collect();
        assert_eq!(months, vec!["2025-01", "2024-06", "2024-01"]);
    }
}
