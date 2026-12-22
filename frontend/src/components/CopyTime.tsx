import type { UtcMicros } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { formatDateTime } from '../utils/dates';

/** When a copy was made, on the shop's clock, or that there is none yet. */
export default function CopyTime({ at }: { at: UtcMicros | null }) {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  return at === null ? t.backup.neverCopied : <bdi dir="ltr">{formatDateTime(at, settings.timeZone)}</bdi>;
}
