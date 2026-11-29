import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import { useSettingsStore } from './useSettingsStore';
import {
  ApplePhotosCollections,
  ApplePhotosInvokes,
  ApplePhotosStatus,
  ApplePhotosTimelineMonth,
  DEFAULT_APPLE_PHOTOS_SETTINGS,
} from '../utils/applePhotosApi';

interface ApplePhotosState {
  status: ApplePhotosStatus | null;
  collections: ApplePhotosCollections | null;
  timeline: ApplePhotosTimelineMonth[];
  isLoading: boolean;
  error: string | null;
  expanded: Set<string>;
  refresh(): Promise<void>;
  loadStatus(): Promise<void>;
  recheckStatus(): Promise<void>;
  requestAccess(): Promise<void>;
  loadCollections(): Promise<void>;
  loadTimeline(): Promise<void>;
  toggleFolder(folderId: string): void;
}

export const useApplePhotosStore = create<ApplePhotosState>((set, get) => {
  const isMacOS = () => useSettingsStore.getState().osPlatform === 'macos';

  const isActive = () => {
    const { appSettings } = useSettingsStore.getState();
    const settings = { ...DEFAULT_APPLE_PHOTOS_SETTINGS, ...appSettings?.applePhotos };
    return isMacOS() && settings.enabled;
  };

  const granted = (status: ApplePhotosStatus) =>
    status.available && (status.authorization === 'authorized' || status.authorization === 'limited');

  return {
    status: null,
    collections: null,
    timeline: [],
    isLoading: false,
    error: null,
    expanded: new Set<string>(),

    loadStatus: async () => {
      if (!isMacOS()) {
        set({ status: null, collections: null, timeline: [], expanded: new Set<string>() });
        return;
      }
      // The status never prompts. It is loaded even while the source is off, so that its cacheRoot keeps
      // ownsPath (and every read-only guard) working for Photos images saved in local albums.
      if (!isActive()) {
        set({ collections: null, timeline: [], expanded: new Set<string>() });
      }
      try {
        const status = await invoke<ApplePhotosStatus>(ApplePhotosInvokes.Status);
        set({ status, error: null });
      } catch (err) {
        set({ error: String(err) });
      }
    },

    refresh: async () => {
      if (!isActive()) {
        // Keep the status (see loadStatus); only drop what the disabled source no longer shows.
        set({
          ...(isMacOS() ? {} : { status: null }),
          collections: null,
          timeline: [],
          isLoading: false,
          error: null,
          expanded: new Set<string>(),
        });
        return;
      }
      set({ isLoading: true, error: null });
      try {
        const status = await invoke<ApplePhotosStatus>(ApplePhotosInvokes.Status);
        set({ status });
        if (granted(status)) {
          await get().loadCollections();
        } else {
          set({ collections: null, timeline: [] });
        }
      } catch (err) {
        set({ error: String(err), collections: null, timeline: [] });
      } finally {
        set({ isLoading: false });
      }
    },

    recheckStatus: async () => {
      const before = get().status;
      if (!isActive() || !before || !granted(before)) {
        // Not granted (or off): a full refresh, which only loads collections once access is granted.
        await get().refresh();
        return;
      }
      // Granted: read only the status, and refresh when it changed, e.g. access revoked in System Settings.
      try {
        const status = await invoke<ApplePhotosStatus>(ApplePhotosInvokes.Status);
        if (status.available !== before.available || status.authorization !== before.authorization) {
          await get().refresh();
        }
      } catch (err) {
        set({ error: String(err) });
      }
    },

    requestAccess: async () => {
      try {
        await invoke<unknown>(ApplePhotosInvokes.RequestAccess);
      } catch (err) {
        // The button is the only path to a prompt; a failure to request is not fatal.
        console.error('Apple Photos access request failed:', err);
      }
      await get().refresh();
    },

    loadCollections: async () => {
      try {
        const collections = await invoke<ApplePhotosCollections>(ApplePhotosInvokes.ListCollections);
        set({ collections, error: null });
      } catch (err) {
        set({ collections: null, error: String(err) });
      }
    },

    loadTimeline: async () => {
      try {
        const timeline = await invoke<ApplePhotosTimelineMonth[]>(ApplePhotosInvokes.Timeline);
        set({ timeline, error: null });
      } catch (err) {
        console.error('Failed to load the Apple Photos timeline:', err);
      }
    },

    toggleFolder: (folderId) => {
      set((state) => {
        const next = new Set(state.expanded);
        if (next.has(folderId)) next.delete(folderId);
        else next.add(folderId);
        return { expanded: next };
      });
    },
  };
});
