import { useApplePhotosStore } from '../store/useApplePhotosStore';
import { ImageFile } from '../types/library';
import { ApplePhotosInvokes } from '../utils/applePhotosApi';
import { invoke } from '@tauri-apps/api/core';
import { LibrarySourceDescriptor } from './types';

export const applePhotosSource: LibrarySourceDescriptor = {
  id: 'applePhotos',
  albumPrefix: 'apple-photos:',
  capabilities: { readOnly: true, writableAlbums: false, originalFolderExport: false },
  ownsPath: (path) => {
    const root = useApplePhotosStore.getState().status?.cacheRoot;
    return !!root && path.startsWith(root + '/');
  },
  getImages: (albumId) => invoke<ImageFile[]>(ApplePhotosInvokes.GetImages, { albumId }),
  canRemoveFromAlbum: () => false,
  placeholder: {
    badge: false,
    tooltip: (t) => t('library.items.applePhotosPlaceholder'),
  },
};
