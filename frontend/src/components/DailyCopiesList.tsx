import { api } from '../api/client';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { formatDateTime } from '../utils/dates';
import { useEmptyText } from './useEmptyText';
import { Async } from './ui';

type Copies = Awaited<ReturnType<typeof api.dailyCopiesList>>;

const loadCopies = () => api.dailyCopiesList();
const NO_COPIES: Copies = [];

/** The daily copies the app keeps by itself, newest first (date and time of each). One tap picks one by its name. */
export default function DailyCopiesList({ disabled, onPick }: { disabled: boolean; onPick: (name: string) => void }) {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const emptyMessage = useEmptyText();
  const { data, loading, error, reload } = useLoad(loadCopies, NO_COPIES);

  return (
    <div className="flex flex-col gap-2">
      <h3 className="font-bold">{t.backup.dailyCopies}</h3>
      <p className="text-sm opacity-70">{t.backup.dailyCopiesHint}</p>
      <Async loading={loading} error={error === null ? null : t.backup.dailyCopiesFailed} onRetry={() => void reload()} rows={2}>
        {data.length === 0 ? (
          <p className="text-sm opacity-60">{emptyMessage('dailyCopies', false)}</p>
        ) : (
          <ul className="max-h-48 space-y-2 overflow-y-auto p-1">
            {data.map((copy) => (
              <li key={copy.name}>
                <button type="button" className="btn btn-lg btn-block justify-start" disabled={disabled} onClick={() => onPick(copy.name)}>
                  <bdi dir="ltr">{formatDateTime(copy.created_at, settings.timeZone)}</bdi>
                </button>
              </li>
            ))}
          </ul>
        )}
      </Async>
    </div>
  );
}
