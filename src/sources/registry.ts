import { useLibraryStore } from '../store/useLibraryStore';
import { ImageFile } from '../types/library';
import { applePhotosSource } from './applePhotos';
import { immichSource } from './immich';
import { LibrarySourceDescriptor } from './types';

const SOURCES: LibrarySourceDescriptor[] = [immichSource, applePhotosSource];

export const sourceForAlbumId = (id: string | null | undefined): LibrarySourceDescriptor | undefined =>
  SOURCES.find((source) => !!id && id.startsWith(source.albumPrefix));

export const isSourceAlbumId = (id: string | null | undefined): boolean => !!sourceForAlbumId(id);

export const sourceForImagePath = (path: string): LibrarySourceDescriptor | undefined => {
  const basePath = path.split('?vc=')[0];
  return SOURCES.find((source) => source.ownsPath(basePath));
};

export const isReadOnlyPath = (path: string): boolean => {
  return !!sourceForImagePath(path)?.capabilities.readOnly;
};

export const loadSourceAlbumImages = (albumId: string): Promise<ImageFile[]> => {
  const source = sourceForAlbumId(albumId);
  if (!source) return Promise.reject(new Error(`Unknown source album: ${albumId}`));
  return source.getImages(albumId);
};

export const markSourceImageLocal = (path: string) => {
  const basePath = path.split('?vc=')[0];
  useLibraryStore.getState().setLibrary((state) => ({
    imageList: state.imageList.map((image) =>
      image.path.split('?vc=')[0] === basePath ? { ...image, is_cloud_placeholder: false } : image,
    ),
  }));
};
