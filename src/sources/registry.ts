import { ImageFile } from '../types/library';
import { immichSource } from './immich';
import { LibrarySourceDescriptor } from './types';

const SOURCES: LibrarySourceDescriptor[] = [immichSource];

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
