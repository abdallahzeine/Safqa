export type DatePick = { d: number | null; m: number | null; y: number | null };

// One formatter per zone: building one costs far more than using it, and a table shows many times.
const formatters = new Map<string, Intl.DateTimeFormat>();

function zoneFormat(timeZone: string): Intl.DateTimeFormat {
  let format = formatters.get(timeZone);
  if (format === undefined) {
    format = new Intl.DateTimeFormat('en-GB', {
      timeZone,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: 'h23',
    });
    formatters.set(timeZone, format);
  }
  return format;
}

// The wall-clock pieces of an instant in the shop's IANA zone, as ASCII digits.
function zoneParts(isoUtc: string, timeZone: string): Record<string, string> {
  const millisecondIso = isoUtc.replace(/(\.\d{3})\d+Z$/, '$1Z');
  const found: Record<string, string> = {};
  for (const { type, value } of zoneFormat(timeZone).formatToParts(Date.parse(millisecondIso))) found[type] = value;
  return found;
}

function displayDay(found: Record<string, string>): string {
  return `${found.day}/${found.month}/${found.year.padStart(4, '0')}`;
}

/** "18/12/2026 01:50", the stored UTC time as the shop's clock showed it. */
export function formatDateTime(isoUtc: string, timeZone: string): string {
  const found = zoneParts(isoUtc, timeZone);
  return `${displayDay(found)} ${found.hour}:${found.minute}`;
}

/** The calendar year the shop's clock shows at this moment, whatever zone the PC is set to. */
export function yearInZone(when: Date, timeZone: string): number {
  const year = zoneFormat(timeZone).formatToParts(when).find((part) => part.type === 'year');
  return Number(year?.value);
}

/** "18/12/2026", the shop's calendar day of the stored UTC time. */
export function formatDay(isoUtc: string, timeZone: string): string {
  return displayDay(zoneParts(isoUtc, timeZone));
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
