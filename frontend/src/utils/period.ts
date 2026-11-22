export type Preset = 'today' | 'this_week' | 'this_month' | 'allTime' | 'custom';

export interface Period {
  preset: Preset;
  from: string;
  to: string;
}

export const DEFAULT_PERIOD: Period = { preset: 'today', from: '', to: '' };

/** Backend query params for a period (sales list + sales report). */
export function periodParams({ preset, from, to }: Period): { preset?: string; from_date?: string; to_date?: string } {
  if (preset === 'allTime') return {};
  if (preset !== 'custom') return { preset };
  return { ...(from ? { from_date: from } : {}), ...(to ? { to_date: to } : {}) };
}