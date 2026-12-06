export type DatePick = { d: number | null; m: number | null; y: number | null };

const twoDigits = (value: number) => String(value).padStart(2, '0');

export function localOffsetMinutes(): number {
  return -new Date().getTimezoneOffset();
}

function localDate(isoUtc: string, offsetMinutes: number): Date {
  const millisecondIso = isoUtc.replace(/(\.\d{3})\d+Z$/, '$1Z');
  return new Date(Date.parse(millisecondIso) + offsetMinutes * 60_000);
}

function displayDay(date: Date): string {
  const year = date.getUTCFullYear();
  const yearText = String(Math.abs(year)).padStart(4, '0');
  return `${twoDigits(date.getUTCDate())}/${twoDigits(date.getUTCMonth() + 1)}/${year < 0 ? '-' : ''}${yearText}`;
}

export function formatDateTime(isoUtc: string, offsetMinutes: number): string {
  const date = localDate(isoUtc, offsetMinutes);
  return `${displayDay(date)} ${twoDigits(date.getUTCHours())}:${twoDigits(date.getUTCMinutes())}`;
}

export function formatDay(isoUtc: string, offsetMinutes: number): string {
  return displayDay(localDate(isoUtc, offsetMinutes));
}

function dateKey({ d, m, y }: DatePick): string | null {
  if (d === null || m === null || y === null || y < 0 || y > 9999) return null;
  const date = new Date(0);
  date.setUTCFullYear(y, m - 1, d);
  if (date.getUTCDate() !== d || date.getUTCMonth() + 1 !== m || date.getUTCFullYear() !== y) return null;
  return date.toISOString().slice(0, 10);
}

export function parseRange(
  from: DatePick,
  to: DatePick,
): { ok: { from: string; to: string } } | { error: 'incomplete' | 'from_after_to' } {
  const fromDate = dateKey(from);
  const toDate = dateKey(to);
  if (fromDate === null || toDate === null) return { error: 'incomplete' };
  if (fromDate > toDate) return { error: 'from_after_to' };
  return { ok: { from: fromDate, to: toDate } };
}
