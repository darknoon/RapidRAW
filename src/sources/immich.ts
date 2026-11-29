import { useImmichStore } from '../store/useImmichStore';
import { getImmichAlbumImages, immichAlbumOf, isImmichPath, removeFromImmichAlbum } from '../utils/immichApi';
import { LibrarySourceDescriptor } from './types';

export const immichSource: LibrarySourceDescriptor = {
  id: 'immich',
  albumPrefix: 'immich:',
  capabilities: { readOnly: false, writableAlbums: true, originalFolderExport: true },
  ownsPath: isImmichPath,
  getImages: (albumId) => getImmichAlbumImages(albumId),
  canRemoveFromAlbum: (albumId) => !!immichAlbumOf(albumId),
  removeFromAlbum: (albumId, paths) => {
    const immichId = immichAlbumOf(albumId);
    if (!immichId) return Promise.reject(new Error(`Cannot remove from Album "${albumId}"`));
    return removeFromImmichAlbum(immichId, paths);
  },
  onAlbumsChanged: () => useImmichStore.getState().loadAlbums(),
  placeholder: {
    badge: true,
    tooltip: (t) => t('library.items.immichPlaceholder'),
  },
};
