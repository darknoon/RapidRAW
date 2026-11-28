import { useEffect, useRef } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { toast } from 'react-toastify';
import { useTranslation } from 'react-i18next';
import { useApplePhotosStore } from '../store/useApplePhotosStore';
import { useSettingsStore } from '../store/useSettingsStore';
import { markSourceImageLocal } from '../sources/registry';

interface DownloadEvent {
  path: string;
  state: 'started' | 'progress' | 'done' | 'error';
  progress?: number;
  error?: string;
}

// Window focus re-checks the status at most this often.
const FOCUS_RECHECK_INTERVAL_MS = 5000;

export function useApplePhotosEvents(_refreshLibrary?: () => void) {
  const { t } = useTranslation();
  const osPlatform = useSettingsStore((state) => state.osPlatform);
  const settingsLoaded = useSettingsStore((state) => state.appSettings !== null);
  const enabled = useSettingsStore((state) => !!state.appSettings?.applePhotos?.enabled);
  const lastFocusCheck = useRef(0);

  // Load the status at startup on macOS (cheap, no prompt) so that ownsPath works in custom
  // albums and in a restored session. Settings load asynchronously, so wait for them, and load
  // again when the source is turned on or off.
  useEffect(() => {
    if (!settingsLoaded) return;
    useApplePhotosStore.getState().loadStatus();
  }, [settingsLoaded, osPlatform, enabled]);

  useEffect(() => {
    const unlisteners = [
      listen<DownloadEvent>('apple-photos-download', ({ payload }) => {
        // Like Immich: no toast per download (the editor's filename pill already shows a
        // spinner while the original loads); only failures are surfaced.
        if (payload.state === 'done') {
          markSourceImageLocal(payload.path);
          return;
        }
        if (payload.state === 'error') {
          toast.error(t('applePhotos.toasts.downloadFailed', { error: payload.error ?? '' }));
        }
      }),
      // Re-check the status on focus (never prompts), so that access granted or revoked in
      // System Settings is noticed. Throttled, since focus changes can come in bursts.
      getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (!focused) return;
        const now = Date.now();
        if (now - lastFocusCheck.current < FOCUS_RECHECK_INTERVAL_MS) return;
        lastFocusCheck.current = now;
        useApplePhotosStore.getState().recheckStatus();
      }),
    ];

    return () => {
      unlisteners.forEach((unlisten) => unlisten.then((fn) => fn()));
    };
  }, [t]);
}
