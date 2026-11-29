import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import { toast } from 'react-toastify';
import Text from '../ui/Text';
import { TextColors, TextVariants } from '../../types/typography';
import Switch from '../ui/Switch';
import Button from '../ui/Button';
import { AppSettings } from '../../types/settings';
import { Invokes } from '../../types/invokes';
import { useSettingsStore } from '../../store/useSettingsStore';
import { useLibraryStore } from '../../store/useLibraryStore';
import { useApplePhotosStore } from '../../store/useApplePhotosStore';
import { isApplePhotosAlbumId, DEFAULT_APPLE_PHOTOS_SETTINGS } from '../../utils/applePhotosApi';
import { formatBytes } from '../../utils/formatBytes';
import { useOsPlatform } from '../../hooks/useOsPlatform';
import { DataConfirmRequest } from '../panel/settings/DataManagementSettings';
import ApplePhotosAccess from './ApplePhotosAccess';

export default function ApplePhotosSettings({
  onRequestConfirm,
  onLibraryRefresh,
}: {
  onRequestConfirm(request: DataConfirmRequest): void;
  onLibraryRefresh(): void;
}) {
  const { t } = useTranslation();
  const osPlatform = useOsPlatform();
  const appSettings = useSettingsStore((state) => state.appSettings);
  const handleSettingsChange = useSettingsStore((state) => state.handleSettingsChange);
  const status = useApplePhotosStore((state) => state.status);
  const isLoading = useApplePhotosStore((state) => state.isLoading);
  const error = useApplePhotosStore((state) => state.error);
  const refresh = useApplePhotosStore((state) => state.refresh);

  const [cacheSize, setCacheSize] = useState<number | null>(null);

  const settings = { ...DEFAULT_APPLE_PHOTOS_SETTINGS, ...appSettings?.applePhotos };

  const loadUsage = useCallback(async () => {
    try {
      const usage = await invoke<{ applePhotos: number }>(Invokes.GetStorageUsage);
      setCacheSize(usage.applePhotos);
    } catch (err) {
      console.error('Failed to read the Apple Photos cache size:', err);
      setCacheSize(null);
    }
  }, []);

  useEffect(() => {
    if (osPlatform !== 'macos' || !settings.enabled) return;
    loadUsage();
    refresh();
  }, [osPlatform, settings.enabled, loadUsage, refresh]);

  if (osPlatform !== 'macos') return null;

  const authorization = status?.authorization;
  const granted = authorization === 'authorized' || authorization === 'limited';

  const saveSettings = async (next: typeof settings) => {
    await handleSettingsChange({ ...appSettings, applePhotos: next } as AppSettings);
  };

  const clearCache = () =>
    onRequestConfirm({
      confirmText: t('settings.data.modals.confirmClear'),
      message: t('settings.data.modals.applePhotosMessage'),
      title: t('settings.data.storage.applePhotos'),
      onConfirm: async () => {
        try {
          await invoke(Invokes.ClearApplePhotosCache);
        } catch (err) {
          console.error('Failed to clear the Apple Photos cache:', err);
          toast.error(`${t('settings.data.storage.applePhotos')}: ${String(err)}`);
        } finally {
          await loadUsage();
          await refresh();
        }
      },
    });

  return (
    <div className="p-6 bg-surface rounded-xl shadow-md">
      <Text variant={TextVariants.title} color={TextColors.accent} className="mb-5">
        {t('applePhotos.settings.title')}
      </Text>
      <Text className="mb-6">{t('applePhotos.settings.description')}</Text>

      <div className="space-y-6">
        <div>
          <Switch
            label={t('applePhotos.settings.enable')}
            checked={settings.enabled}
            onChange={(value: boolean) => {
              // Turning it on never requests access; that is only done by the Allow button.
              void saveSettings({ ...settings, enabled: value });
              refresh();
            }}
          />
          <Text variant={TextVariants.small} color={TextColors.secondary} className="mt-1">
            {t('applePhotos.settings.enableDesc')}
          </Text>
        </div>

        {settings.enabled && (
          <>
            {status?.available !== false && (
              <div>
                <Text variant={TextVariants.heading} className="mb-2">
                  {t('applePhotos.settings.permission')}
                </Text>
                {!status ? (
                  // Until the status is known, never offer the Allow button.
                  <Text variant={TextVariants.small} className="text-text-secondary">
                    {error ? t('applePhotos.section.error') : t('applePhotos.section.loading')}
                  </Text>
                ) : granted ? (
                  <Text variant={TextVariants.small} className="text-text-secondary">
                    {authorization === 'limited'
                      ? t('applePhotos.settings.statusLimited')
                      : t('applePhotos.settings.statusAuthorized')}
                  </Text>
                ) : (
                  <ApplePhotosAccess
                    authorization={status.authorization as 'notDetermined' | 'denied' | 'restricted'}
                  />
                )}
              </div>
            )}

            <div>
              <Switch
                label={t('applePhotos.settings.preferRaw')}
                checked={settings.preferRaw}
                onChange={(value: boolean) => {
                  void saveSettings({ ...settings, preferRaw: value });
                  // Refresh the current view if it is an Apple Photos view.
                  const activeAlbumId = useLibraryStore.getState().activeAlbumId;
                  if (activeAlbumId && isApplePhotosAlbumId(activeAlbumId)) {
                    onLibraryRefresh();
                  }
                }}
              />
              <Text variant={TextVariants.small} color={TextColors.secondary} className="mt-1">
                {t('applePhotos.settings.preferRawDesc')}
              </Text>
            </div>

            <div>
              <div className="flex items-center justify-between gap-2">
                <Text variant={TextVariants.heading}>{t('applePhotos.settings.cache')}</Text>
                <Text variant={TextVariants.small} className="text-text-secondary">
                  {cacheSize === null ? '…' : formatBytes(cacheSize, t, 1)}
                  {' / '}
                  {settings.cacheLimitGb} GB
                </Text>
              </div>
              <Text variant={TextVariants.small} color={TextColors.secondary} className="mt-1">
                {t('applePhotos.settings.cacheDesc')}
              </Text>
              <div className="mt-2 flex items-center gap-2">
                <Button className="min-w-32 text-xs" onClick={clearCache} disabled={isLoading || (cacheSize ?? 0) <= 0}>
                  {t('applePhotos.settings.clear')}
                </Button>
              </div>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
