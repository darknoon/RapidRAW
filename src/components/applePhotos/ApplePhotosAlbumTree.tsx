import { ReactNode, useMemo } from 'react';
import { Folder, FolderOpen, ChevronDown, ChevronRight, Album as AlbumIcon, Users } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import Text from '../ui/Text';
import { TextVariants, TextColors, TextWeights } from '../../types/typography';
import { useSettingsStore } from '../../store/useSettingsStore';
import { SortDirection } from '../../types/library';
import { useApplePhotosStore } from '../../store/useApplePhotosStore';
import { ApplePhotosAlbum, ApplePhotosNode } from '../../utils/applePhotosApi';
import { FolderTreeSort } from '../../types/settings';
import SourceRow from '../sources/SourceRow';

const defaultSort: FolderTreeSort = { key: 'name', order: SortDirection.Ascending };

type FolderNode = Extract<ApplePhotosNode, { type: 'folder' }>;
type AlbumNode = Extract<ApplePhotosNode, { type: 'album' }>;

const isFolderNode = (node: ApplePhotosNode): node is FolderNode => node.type === 'folder';
const isAlbumNode = (node: ApplePhotosNode): node is AlbumNode => node.type === 'album';

const sortAlbums = (albums: ApplePhotosAlbum[], sort: FolderTreeSort): ApplePhotosAlbum[] =>
  [...albums].sort((a, b) => {
    let comparison = 0;
    if (sort.key === 'name') comparison = a.name.localeCompare(b.name);
    else if (sort.key === 'imageCount') comparison = (a.count ?? 0) - (b.count ?? 0);
    return sort.order === SortDirection.Ascending ? comparison : -comparison;
  });

export const flattenAlbums = (nodes: ApplePhotosNode[]): ApplePhotosAlbum[] => {
  const out: ApplePhotosAlbum[] = [];
  for (const node of nodes) {
    if (node.type === 'album') out.push(node);
    else out.push(...flattenAlbums(node.children));
  }
  return out;
};

export default function ApplePhotosAlbumTree({
  albums,
  sharedAlbums,
  searchQuery,
  selectedAlbumId,
  showCounts,
  onSelectAlbum,
}: {
  albums: ApplePhotosNode[];
  sharedAlbums: ApplePhotosAlbum[];
  searchQuery: string;
  selectedAlbumId: string | null;
  showCounts: boolean;
  onSelectAlbum(albumId: string, albumName: string, images: string[]): void;
}) {
  const { t } = useTranslation();
  const appSettings = useSettingsStore((state) => state.appSettings);
  const sort = appSettings?.folderTreeSort ?? defaultSort;

  const expandedSet = useApplePhotosStore((state) => state.expanded);
  const toggleFolder = useApplePhotosStore((state) => state.toggleFolder);

  const query = searchQuery.trim().toLowerCase();

  const flatAlbums = useMemo(() => [...flattenAlbums(albums), ...sharedAlbums], [albums, sharedAlbums]);

  const visibleAlbums = useMemo(() => {
    const matching = query ? flatAlbums.filter((a) => a.name.toLowerCase().includes(query)) : flatAlbums;
    return sortAlbums(matching, sort);
  }, [flatAlbums, query, sort]);

  const folderNodes = useMemo(() => albums.filter(isFolderNode), [albums]);
  const standaloneAlbums = useMemo(() => albums.filter(isAlbumNode), [albums]);

  const renderAlbum = (album: ApplePhotosAlbum, rowKey?: string) => (
    <SourceRow
      key={album.id}
      rowKey={rowKey ?? album.id}
      icon={album.kind === 'shared' ? Users : AlbumIcon}
      label={album.name}
      count={album.count ?? undefined}
      showCount={showCounts}
      isSelected={selectedAlbumId === album.id}
      onSelect={() => onSelectAlbum(album.id, album.name, [])}
    />
  );

  // Folders can nest: a folder lists its subfolders first, then its albums (sorted).
  const renderFolder = (folder: FolderNode): ReactNode => {
    const isExpanded = expandedSet.has(folder.id);
    return (
      <div key={folder.id}>
        <SourceRow
          rowKey={folder.id}
          icon={isExpanded ? FolderOpen : Folder}
          label={folder.name}
          isSelected={false}
          onSelect={() => toggleFolder(folder.id)}
          trailing={isExpanded ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        />
        {isExpanded && (
          <div className="pl-4">
            {folder.children.filter(isFolderNode).map((child) => renderFolder(child))}
            {sortAlbums(folder.children.filter(isAlbumNode), sort).map((album) =>
              renderAlbum(album, `${folder.id}-${album.id}`),
            )}
          </div>
        )}
      </div>
    );
  };

  if (query) {
    // During search, matching albums are shown as a flat list — no folders, no chevrons.
    return <div className="pl-2">{visibleAlbums.map((album) => renderAlbum(album))}</div>;
  }

  return (
    <div className="pl-2">
      {folderNodes.map((folder) => renderFolder(folder))}
      {sortAlbums(standaloneAlbums, sort).map((album) => renderAlbum(album))}
      {sharedAlbums.length > 0 && (
        <>
          <Text
            variant={TextVariants.small}
            color={TextColors.secondary}
            weight={TextWeights.medium}
            className="px-3 pt-2 pb-1"
          >
            {t('applePhotos.section.sharedAlbums')}
          </Text>
          {sortAlbums(sharedAlbums, sort).map((album) => renderAlbum(album))}
        </>
      )}
    </div>
  );
}
