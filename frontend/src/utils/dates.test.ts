import { expect, it } from 'vitest';
import { formatDateTime, formatDay, parseRange, yearInZone } from './dates';

const utc = '2026-11-23T12:54:00.000000Z';
const day = { d: 23, m: 11, y: 2026 };

it('formats UTC timestamps and local days in the shop zone with Western digits', () => {
  expect(formatDateTime(utc, 'Asia/Damascus')).toBe('23/11/2026 15:54');
  expect(formatDateTime('2026-11-23T22:30:00.000000Z', 'Asia/Damascus')).toBe('24/11/2026 01:30');
  expect(formatDay(utc, 'Asia/Damascus')).toBe('23/11/2026');
});

it('the same instant shows a different day in a different zone', () => {
  const instant = '2026-12-18T00:30:00.123456Z';
  expect(formatDateTime(instant, 'Asia/Damascus')).toBe('18/12/2026 03:30');
  expect(formatDateTime(instant, 'America/New_York')).toBe('17/12/2026 19:30');
  expect(formatDay(instant, 'Asia/Damascus')).toBe('18/12/2026');
  expect(formatDay(instant, 'America/New_York')).toBe('17/12/2026');
});

it('midnight shows as 00:00 and the year keeps four digits', () => {
  expect(formatDateTime('2026-12-17T21:00:00.000000Z', 'Asia/Damascus')).toBe('18/12/2026 00:00');
  expect(formatDay('0099-01-02T12:00:00.000000Z', 'UTC')).toBe('02/01/0099');
});

it('parseRange accepts valid ranges and rejects incomplete or reversed ones', () => {
  expect(parseRange(day, day)).toEqual({ ok: { from: '2026-11-23', to: '2026-11-23' } });
  expect(parseRange(day, { ...day, d: 22 })).toEqual({ error: 'from_after_to' });
  expect(parseRange({ ...day, m: null }, day)).toEqual({ error: 'incomplete' });
});

it('yearInZone is the shop calendar year, not the PC year', () => {
  const lateNewYearsEve = new Date('2026-12-31T22:30:00Z');
  expect(yearInZone(lateNewYearsEve, 'Asia/Damascus')).toBe(2027);
  expect(yearInZone(lateNewYearsEve, 'Europe/London')).toBe(2026);
});
