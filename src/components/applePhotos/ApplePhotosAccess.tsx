import { useTranslation } from 'react-i18next';
import { invoke } from '@tauri-apps/api/core';
import Text from '../ui/Text';
import { TextVariants, TextWeights } from '../../types/typography';
import { useApplePhotosStore } from '../../store/useApplePhotosStore';
import { ApplePhotosInvokes } from '../../utils/applePhotosApi';

export default function ApplePhotosAccess({
  authorization,
}: {
  authorization: 'notDetermined' | 'denied' | 'restricted';
}) {
  const { t } = useTranslation();
  const requestAccess = useApplePhotosStore((state) => state.requestAccess);

  if (authorization === 'restricted') {
    return (
      <Text variant={TextVariants.small} weight={TextWeights.medium} className="text-text-secondary">
        {t('applePhotos.access.restricted')}
      </Text>
    );
  }

  if (authorization === 'denied') {
    return (
      <div className="flex flex-col gap-2">
        <Text variant={TextVariants.small} weight={TextWeights.medium} className="text-text-secondary">
          {t('applePhotos.access.denied')}
        </Text>
        <button
          onClick={() => invoke(ApplePhotosInvokes.OpenPrivacySettings).catch(() => undefined)}
          className="self-start text-xs font-semibold text-text-secondary underline underline-offset-2 hover:text-accent transition-colors"
        >
          {t('applePhotos.access.openSettings')}
        </button>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-2">
      <Text variant={TextVariants.small} weight={TextWeights.medium} className="text-text-secondary">
        {t('applePhotos.access.notDeterminedHint')}
      </Text>
      <button
        onClick={() => requestAccess()}
        className="self-start px-3 py-1.5 rounded-md bg-accent text-button-text text-xs font-semibold hover:brightness-110 transition-colors"
      >
        {t('applePhotos.access.request')}
      </button>
    </div>
  );
}
