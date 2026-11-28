export const APPLE_PHOTOS_ALBUM_PREFIX = 'apple-photos:';
export const APPLE_PHOTOS_RECENT_ID = 'apple-photos:recent';

export type PhotosAuthorization = 'notDetermined' | 'restricted' | 'denied' | 'authorized' | 'limited';

export interface ApplePhotosStatus {
  available: boolean;
  authorization: PhotosAuthorization;
  cacheRoot: string | null;
}

export interface ApplePhotosTimelineMonth {
  id: string; // apple-photos:month:YYYY-MM
  month: string; // YYYY-MM
  count: number;
}

export interface ApplePhotosAlbum {
  id: string;
  name: string;
  count: number | null;
  kind: 'user' | 'shared' | 'smart';
}

export type ApplePhotosNode =
  ({ type: 'album' } & ApplePhotosAlbum) | { type: 'folder'; id: string; name: string; children: ApplePhotosNode[] };

export interface ApplePhotosCollections {
  smartAlbums: ApplePhotosAlbum[];
  albums: ApplePhotosNode[];
  sharedAlbums: ApplePhotosAlbum[];
}

export interface ApplePhotosDownloadEvent {
  path: string;
  state: 'started' | 'progress' | 'done' | 'error';
  progress?: number;
  error?: string;
}

export const ApplePhotosInvokes = {
  Status: 'apple_photos_status',
  RequestAccess: 'apple_photos_request_access',
  OpenPrivacySettings: 'apple_photos_open_privacy_settings',
  Timeline: 'apple_photos_timeline',
  ListCollections: 'apple_photos_list_collections',
  GetImages: 'apple_photos_get_images', // args: { albumId }
} as const;

export const DEFAULT_APPLE_PHOTOS_SETTINGS = {
  enabled: false,
  cacheLimitGb: 20,
  preferRaw: true,
};

export function isApplePhotosAlbumId(id: string | null | undefined): boolean {
  return !!id && id.startsWith(APPLE_PHOTOS_ALBUM_PREFIX);
}
