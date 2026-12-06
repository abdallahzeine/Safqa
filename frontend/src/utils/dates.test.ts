import { expect, it } from 'vitest';
import { formatDateTime, formatDay, parseRange } from './dates';

const utc = '2026-11-23T12:54:00.000000Z';
const day = { d: 23, m: 11, y: 2026 };

it('formats a UTC timestamp using the supplied offset and Western digits', () => {
  expect(formatDateTime(utc, 180)).toBe('23/11/2026 15:54');
});

it('rolls into the next day when the offset crosses midnight', () => {
  expect(formatDateTime('2026-11-23T22:30:00.000000Z', 180)).toBe('24/11/2026 01:30');
});

it('formats just the local day', () => {
  expect(formatDay(utc, 180)).toBe('23/11/2026');
});

it('rejects a reversed range', () => {
  expect(parseRange(day, { ...day, d: 22 })).toEqual({ error: 'from_after_to' });
});

it('reports a missing month as incomplete', () => {
  expect(parseRange({ ...day, m: null }, day)).toEqual({ error: 'incomplete' });
});

it('accepts the same day for both ends of a range', () => {
  expect(parseRange(day, day)).toEqual({ ok: { from: '2026-11-23', to: '2026-11-23' } });
});
