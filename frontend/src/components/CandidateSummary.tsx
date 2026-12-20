import type { CommandOutput } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { groupWarnings, labelFor } from '../utils/candidate';
import { backupTime } from '../utils/restoredNotice';
import { Row } from './ui';

/** A file the owner picked (an old shop database or a Safqa backup) that Rust has read but not applied yet. */
export type Candidate = NonNullable<CommandOutput<'restore_prepare'>>;

const IMPORT_SUMMARY_KEYS = ['products', 'sales', 'debts', 'users'];

function CandidateCounts({ counts, labels }: { counts: [string, number][]; labels: Readonly<Record<string, string>> }) {
  const { t } = useLanguage();
  return (
    <ul className="mt-1 grid grid-cols-1 gap-x-6 gap-y-1 sm:grid-cols-2">
      {counts.map(([key, count]) => (
        <li key={key} className="flex justify-between gap-3">
          <span>{labelFor(labels, key, t.candidate.unknownCount)}</span>
          <span dir="ltr" className="font-bold">
            {count}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** What a picked file contains: its name, the backup date, what is inside, and the known problems. */
export default function CandidateSummary({ candidate }: { candidate: Candidate }) {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const importing = candidate.kind === 'legacy_import';
  const counts = Object.entries(candidate.counts);
  const summaryCounts = importing
    ? IMPORT_SUMMARY_KEYS.filter((key) => Object.hasOwn(candidate.counts, key))
        .map((key): [string, number] => [key, candidate.counts[key]])
    : counts;
  const moreCounts = importing ? counts.filter(([key]) => !IMPORT_SUMMARY_KEYS.includes(key)) : [];
  const labels = importing ? { ...t.candidate.counts, users: t.candidate.staff } : t.candidate.counts;
  const warnings = groupWarnings(candidate.anomalies);

  return (
    <div className="flex flex-col gap-3 text-sm">
      <Row label={t.backup.file}>
        <span dir="ltr">{candidate.source_filename}</span>
      </Row>
      {candidate.shop_name !== null && <Row label={t.backup.shopName}>{candidate.shop_name}</Row>}
      {candidate.kind === 'backup_restore' && (
        <Row label={t.backup.madeOn}>
          {candidate.backup_created_at === null
            ? t.backup.unknownDate
            : <bdi dir="ltr">{backupTime(candidate.backup_created_at, candidate.time_zone, settings.timeZone)}</bdi>}
        </Row>
      )}
      {summaryCounts.length > 0 && (
        <div>
          <p className="opacity-70">{t.candidate.countsTitle}</p>
          <CandidateCounts counts={summaryCounts} labels={labels} />
        </div>
      )}
      {candidate.kind === 'backup_restore' && candidate.staff_changes === null && (
        <p>{t.candidate.staffComparisonUnavailable}</p>
      )}
      {!!candidate.staff_changes?.length && (
        <div role="alert" className="alert alert-warning">
          <div>
            <p className="font-medium">{t.candidate.staffChangesTitle}</p>
            <ul>
              {candidate.staff_changes.map(({ username, changes }) => (
                <li key={username}>
                  <bdi>{username}</bdi>{': '}{changes.map(change => t.candidate.staffChanges[change]).join(' · ')}
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {moreCounts.length > 0 && (
        <details className="collapse collapse-arrow border border-base-300">
          <summary className="collapse-title font-medium">{t.candidate.details}</summary>
          <div className="collapse-content">
            <CandidateCounts counts={moreCounts} labels={labels} />
          </div>
        </details>
      )}
      {warnings.length > 0 && (
        <div className="alert alert-warning alert-soft">
          <div className="w-full min-w-0">
            <p className="font-bold">{t.candidate.warningsTitle}</p>
            <p className="text-xs opacity-70">{t.candidate.warningsHint}</p>
            <ul className="mt-2 max-h-48 list-disc space-y-1 overflow-y-auto ps-5">
              {warnings.map(({ code, count }) => (
                <li key={code}>
                  {labelFor(t.candidate.warnings, code, t.candidate.unknownWarning)}
                  {count > 1 && (
                    <span dir="ltr" className="opacity-70">
                      {' '}
                      ×{count}
                    </span>
                  )}
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </div>
  );
}
