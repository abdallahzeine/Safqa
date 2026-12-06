import { parseRange, type DatePick } from './dates';

export type Preset = 'today' | 'this_week' | 'this_month' | 'allTime' | 'custom';

export interface Period {
  preset: Preset;
  from: DatePick;
  to: DatePick;
}

const EMPTY_DATE: DatePick = { d: null, m: null, y: null };

export const DEFAULT_PERIOD: Period = { preset: 'today', from: EMPTY_DATE, to: EMPTY_DATE };

export function pickedRange(from: DatePick, to: DatePick): ReturnType<typeof parseRange> | null {
  if ([from, to].some(({ d, m, y }) => d === null || m === null || y === null)) return null;
  return parseRange(from, to);
}

/** Backend query params, or null while the custom range is incomplete or invalid. */
export function periodParams({
  preset,
  from,
  to,
}: Period): { preset?: 'today' | 'this_week' | 'this_month'; from_date?: string; to_date?: string } | null {
  if (preset === 'allTime') return {};
  if (preset !== 'custom') return { preset };
  const range = pickedRange(from, to);
  return range && 'ok' in range ? { from_date: range.ok.from, to_date: range.ok.to } : null;
}
