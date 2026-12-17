import { expect, it } from 'vitest';
import { formatDateTime, formatDay, parseRange } from './dates';

const utc = '2026-11-23T12:54:00.000000Z';
const day = { d: 23, m: 11, y: 2026 };

it('formats UTC timestamps and local days using the supplied offset and Western digits', () => {
  expect(formatDateTime(utc, 180)).toBe('23/11/2026 15:54');
  expect(formatDateTime('2026-11-23T22:30:00.000000Z', 180)).toBe('24/11/2026 01:30');
  expect(formatDay(utc, 180)).toBe('23/11/2026');
});

it('parseRange accepts valid ranges and rejects incomplete or reversed ones', () => {
  expect(parseRange(day, day)).toEqual({ ok: { from: '2026-11-23', to: '2026-11-23' } });
  expect(parseRange(day, { ...day, d: 22 })).toEqual({ error: 'from_after_to' });
  expect(parseRange({ ...day, m: null }, day)).toEqual({ error: 'incomplete' });
});
