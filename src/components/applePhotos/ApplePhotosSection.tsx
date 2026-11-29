import { ReactNode, useEffect } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import clsx from 'clsx';
import { Heart, Clock, Library, RefreshCw, Camera, Users, ChevronDown, ChevronRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import Text from '../ui/Text';
import { TextColors, TextVariants, TextWeights } from '../../types/typography';
import { useSettingsStore } from '../../store/useSettingsStore';
import { useApplePhotosStore } from '../../store/useApplePhotosStore';
import { APPLE_PHOTOS_RECENT_ID, DEFAULT_APPLE_PHOTOS_SETTINGS } from '../../utils/applePhotosApi';
import ApplePhotosAccess from './ApplePhotosAccess';
import ApplePhotosAlbumTree, { flattenAlbums } from './ApplePhotosAlbumTree';
import SourceRow from '../sources/SourceRow';
import SourceTimeline from '../sources/SourceTimeline';
import { useOsPlatform } from '../../hooks/useOsPlatform';

const ALBUMS_SECTION = 'apple-photos-albums';

interface ApplePhotosSectionProps {
  header: ReactNode;
  isOpen: boolean;
  onSelectAlbum(albumId: string, albumName: string, images: string[]): void;
  searchQuery: string;
  selectedAlbumId: string | null;
  showImageCounts: boolean;
  onRefreshLibrary?(): void;
}

export default function ApplePhotosSection({
  header,
  isOpen,
  onSelectAlbum,
  searchQuery,
  selectedAlbumId,
  showImageCounts,
  onRefreshLibrary,
}: ApplePhotosSectionProps) {
  const { t } = useTranslation();
  const osPlatform = useOsPlatform();
  const appSettings = useSettingsStore((state) => state.appSettings);
  const handleSettingsChange = useSettingsStore((state) => state.handleSettingsChange);
  const refresh = useApplePhotosStore((state) => state.refresh);
  const status = useApplePhotosStore((state) => state.status);
  const collections = useApplePhotosStore((state) => state.collections);
  const timeline = useApplePhotosStore((state) => state.timeline);
  const loadTimeline = useApplePhotosStore((state) => state.loadTimeline);
  const isLoading = useApplePhotosStore((state) => state.isLoading);
  const error = useApplePhotosStore((state) => state.error);

  const settings = { ...DEFAULT_APPLE_PHOTOS_SETTINGS, ...appSettings?.applePhotos };
  const openSections = appSettings?.openTreeSections ?? ['current'];
  const isAlbumsOpen = openSections.includes(ALBUMS_SECTION);
  const query = searchQuery.trim();

  useEffect(() => {
    refresh();
  }, [refresh]);

  const toggleAlbums = () => {
    if (!appSettings) return;
    const newSections = isAlbumsOpen
      ? openSections.filter((s) => s !== ALBUMS_SECTION)
      : [...openSections, ALBUMS_SECTION];
    handleSettingsChange({ ...appSettings, openTreeSections: newSections });
  };

  const authorization = status?.authorization;

  // Render nothing unless all three hold: macOS, enabled, and available.
  if (osPlatform !== 'macos' || !settings.enabled || !status?.available) {
    return null;
  }

  const favorites = collections?.smartAlbums.find((album) => album.id === 'apple-photos:smart:favorites');
  const raw = collections?.smartAlbums.find((album) => album.id === 'apple-photos:smart:raw');
  const granted = authorization === 'authorized' || authorization === 'limited';

  // Albums at any depth of the folder tree, plus shared albums.
  const albumCount = flattenAlbums(collections?.albums ?? []).length + (collections?.sharedAlbums.length ?? 0);

  return (
    <>
      <div>{header}</div>
      {!granted && authorization && (
        <div className="px-3 pb-1">
          <ApplePhotosAccess authorization={authorization as 'notDetermined' | 'denied' | 'restricted'} />
        </div>
      )}
      <AnimatePresence initial={false}>
        {isOpen && (
          <motion.div
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: 'auto', opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.2, ease: 'easeInOut' }}
            className="overflow-hidden"
          >
            <div className="pt-1 pb-2">
              {granted && authorization === 'limited' && (
                <Text
                  variant={TextVariants.small}
                  color={TextColors.secondary}
                  weight={TextWeights.medium}
                  className="flex items-center gap-2 px-3 pb-1"
                >
                  <Users size={13} className="shrink-0" />
                  <span>{t('applePhotos.section.limited')}</span>
                </Text>
              )}
              {granted && (
                <>
                  {!query && (
                    <>
                      <SourceRow
                        rowKey="recents"
                        icon={Clock}
                        label={t('applePhotos.section.recents')}
                        isSelected={selectedAlbumId === APPLE_PHOTOS_RECENT_ID}
                        onSelect={() => onSelectAlbum(APPLE_PHOTOS_RECENT_ID, t('applePhotos.section.recents'), [])}
                      />
                      <SourceTimeline
                        label={t('applePhotos.section.timeline')}
                        months={timeline}
                        onExpand={loadTimeline}
                        selectedAlbumId={selectedAlbumId}
                        onSelectAlbum={onSelectAlbum}
                        showCounts={showImageCounts}
                      />
                      <div className="flex flex-col gap-1 my-1">
                        {favorites && (
                          <SourceRow
                            rowKey="smart-favorites"
                            icon={Heart}
                            label={t('applePhotos.section.favorites')}
                            count={favorites.count ?? undefined}
                            showCount={showImageCounts}
                            isSelected={selectedAlbumId === favorites.id}
                            onSelect={() => onSelectAlbum(favorites.id, t('applePhotos.section.favorites'), [])}
                          />
                        )}
                        {raw && (
                          <SourceRow
                            rowKey="smart-raw"
                            icon={Camera}
                            label={t('applePhotos.section.raw')}
                            count={raw.count ?? undefined}
                            showCount={showImageCounts}
                            isSelected={selectedAlbumId === raw.id}
                            onSelect={() => onSelectAlbum(raw.id, t('applePhotos.section.raw'), [])}
                          />
                        )}
                      </div>
                      <SourceRow
                        rowKey="albums"
                        icon={Library}
                        label={t('applePhotos.section.albums')}
                        count={albumCount}
                        showCount
                        isSelected={false}
                        onSelect={toggleAlbums}
                        trailing={isAlbumsOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                      />
                    </>
                  )}

                  {(query || isAlbumsOpen) && (
                    <div className={clsx(!query && 'pl-4')}>
                      <ApplePhotosAlbumTree
                        albums={collections?.albums ?? []}
                        sharedAlbums={collections?.sharedAlbums ?? []}
                        searchQuery={query}
                        selectedAlbumId={selectedAlbumId}
                        showCounts={showImageCounts}
                        onSelectAlbum={onSelectAlbum}
                      />
                    </div>
                  )}

                  {error && (
                    <Text variant={TextVariants.small} className="p-2 text-center" data-tooltip={error}>
                      {t('applePhotos.section.error')}
                    </Text>
                  )}
                  {!error && !isLoading && !collections && !query && (
                    <Text variant={TextVariants.small} className="p-2 text-center text-text-secondary">
                      {t('applePhotos.section.empty')}
                    </Text>
                  )}

                  {!query && (
                    <Text
                      as="div"
                      weight={TextWeights.medium}
                      className="flex items-center gap-2 p-2 mt-1 rounded-md transition-opacity opacity-70 hover:opacity-100 hover:bg-card-active cursor-pointer hover:text-text-primary"
                      onClick={() => {
                        if (isLoading) return;
                        refresh();
                        onRefreshLibrary?.();
                      }}
                    >
                      <div className="relative w-4 h-4 ml-1 shrink-0 flex items-center justify-center">
                        <RefreshCw size={14} className={clsx(isLoading && 'animate-spin')} />
                      </div>
                      <span className="select-none">
                        {isLoading ? t('applePhotos.section.loading') : t('applePhotos.section.refresh')}
                      </span>
                    </Text>
                  )}
                </>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}
