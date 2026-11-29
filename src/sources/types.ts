import { TFunction } from 'i18next';
import { ImageFile } from '../types/library';

export type SourceId = 'immich' | 'applePhotos';

export interface SourceCapabilities {
  readOnly: boolean;
  writableAlbums: boolean;
  originalFolderExport: boolean;
}

export interface LibrarySourceDescriptor {
  id: SourceId;
  albumPrefix: string;
  capabilities: SourceCapabilities;
  ownsPath(basePath: string): boolean; // path before '?vc='
  getImages(albumId: string): Promise<ImageFile[]>;
  canRemoveFromAlbum(albumId: string): boolean;
  removeFromAlbum?(albumId: string, paths: string[]): Promise<void>;
  onAlbumsChanged?(): void;
  placeholder: {
    badge: boolean;
    tooltip(t: TFunction): string;
  };
}
