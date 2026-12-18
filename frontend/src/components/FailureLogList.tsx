import { api } from '../api/client';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { formatDateTime } from '../utils/dates';
import { failureLogSentence } from '../utils/failureLogSentence';
import { Async, Button, TableBox } from './ui';

const EMPTY: Awaited<ReturnType<typeof api.failureLogList>> = [];

export default function FailureLogList() {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const { data, loading, error, reload } = useLoad(api.failureLogList, EMPTY);

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <Button className="btn-sm self-end" disabled={loading} onClick={() => void reload()}>
        {t.failureLog.refresh}
      </Button>
      <Async loading={loading} error={error} onRetry={() => void reload()} rows={2}>
        {data.length === 0 ? (
          <p className="text-sm text-base-content/70">{t.failureLog.empty}</p>
        ) : (
          <TableBox>
            <table className="table table-sm align-top" aria-label={t.nav.failureLog}>
              <thead>
                <tr>
                  <th scope="col" className="text-start">{t.failureLog.time}</th>
                  <th scope="col" className="text-start">{t.failureLog.problem}</th>
                </tr>
              </thead>
              <tbody>
                {data.map((entry, index) => (
                  <tr key={`${entry.at_utc}:${index}`} className="align-top">
                    <td className="whitespace-nowrap">
                      <time dateTime={entry.at_utc} dir="ltr">
                        {formatDateTime(entry.at_utc, settings.timeZone)}
                      </time>
                    </td>
                    <td>
                      <bdi>{failureLogSentence(entry, t)}</bdi>
                      {entry.detail && (
                        <p dir="auto" className="mt-1 text-xs break-words whitespace-pre-wrap text-base-content/70">
                          {entry.detail}
                        </p>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>
        )}
      </Async>
    </div>
  );
}
