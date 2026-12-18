import { useId } from 'react';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { yearInZone, type DatePick } from '../utils/dates';
import { pickedRange, type Period, type Preset } from '../utils/period';
import { Choice, Field } from './ui';

const DAYS = Array.from({ length: 31 }, (_, index) => ({ value: index + 1, label: index + 1 }));
const PRESETS: Preset[] = ['today', 'this_week', 'this_month', 'allTime', 'custom'];

function DateFields({
  label,
  pick,
  years,
  onChange,
}: {
  label: string;
  pick: DatePick;
  years: typeof DAYS;
  onChange: (pick: DatePick) => void;
}) {
  const { t } = useLanguage();
  const parts: { key: keyof DatePick; label: string; options: { value: number; label: number | string }[] }[] = [
    { key: 'd', label: t.dateRange.day, options: DAYS },
    { key: 'm', label: t.dateRange.month, options: t.dateRange.months.map((label, index) => ({ value: index + 1, label })) },
    { key: 'y', label: t.dateRange.year, options: years },
  ];

  return (
    <Field label={label}>
      <div className="grid grid-cols-[5rem_7.5rem_5.5rem] gap-1">
        {parts.map(({ key, label, options }) => (
          <select
            key={key}
            className="select select-sm w-full"
            aria-label={label}
            value={pick[key] ?? ''}
            onChange={(event) => {
              const value = event.currentTarget.value;
              onChange({ ...pick, [key]: value === '' ? null : Number(value) });
            }}
          >
            <option value="">{label}</option>
            {options.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
          </select>
        ))}
      </div>
    </Field>
  );
}

/**
 * Period presets and a custom date range, shared by History and Reports. With `unset`, no period
 * applies right now (Reports is showing one shift): no button looks chosen and the dates are hidden,
 * and choosing a button brings the period back.
 */
export function PeriodFilter({
  value,
  onChange,
  unset = false,
}: {
  value: Period;
  onChange: (next: Period) => void;
  unset?: boolean;
}) {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const messageId = useId();
  const isCustom = !unset && value.preset === 'custom';
  const range = isCustom ? pickedRange(value.from, value.to) : null;
  const error = range && 'error' in range ? t.dateRange[range.error] : null;
  const currentYear = yearInZone(new Date(), settings.timeZone);
  const firstYear = Math.min(2020, currentYear);
  const years = Array.from({ length: currentYear + 2 - firstYear }, (_, index) => {
    const year = firstYear + index;
    return { value: year, label: year };
  });

  return (
    <div className="flex flex-wrap items-start gap-4">
      <Field label={t.reports.period}>
        <Choice
          value={unset ? null : value.preset}
          options={PRESETS.map((id) => ({ id, label: t.presets[id] }))}
          onChange={(preset) => onChange({ ...value, preset })}
          className="flex-wrap"
        />
      </Field>
      {isCustom && (
        <div role="group" aria-label={t.presets.custom} aria-describedby={error || range === null ? messageId : undefined}>
          <div className="flex flex-wrap gap-x-4">
            <DateFields label={t.forms.fromDate} pick={value.from} years={years} onChange={(from) => onChange({ ...value, from })} />
            <DateFields label={t.forms.toDate} pick={value.to} years={years} onChange={(to) => onChange({ ...value, to })} />
          </div>
          {error && <p id={messageId} role="alert" className="mt-1 text-xs text-error">{error}</p>}
          {range === null && <p id={messageId} className="mt-1 text-xs opacity-60">{t.dateRange.pickBoth}</p>}
        </div>
      )}
    </div>
  );
}
