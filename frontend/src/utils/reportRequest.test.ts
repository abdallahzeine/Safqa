import { expect, test } from 'vitest';
import { idSchema } from '../api/contracts';
import { DEFAULT_PERIOD, type Period } from './period';
import { reportRequests } from './reportRequest';

const id = (value: number) => idSchema.parse(value);
const none = { cashierId: null, shiftId: null };

test('Today with no filters asks for the day and nothing else', () => {
  expect(reportRequests({ period: DEFAULT_PERIOD, ...none })).toEqual({
    params: { preset: 'today' },
    document: { kind: 'report', preset: 'today' },
  });
});

test('a cashier is added to the period', () => {
  expect(reportRequests({ period: DEFAULT_PERIOD, cashierId: id(2), shiftId: null })).toEqual({
    params: { preset: 'today', cashier_id: 2 },
    document: { kind: 'report', preset: 'today', cashier_id: 2 },
  });
});

test('a shift replaces the period, so the two are never sent together', () => {
  const custom: Period = {
    preset: 'custom',
    from: { d: 1, m: 12, y: 2026 },
    to: { d: 5, m: 12, y: 2026 },
  };
  const expected = {
    params: { shift_id: 3, cashier_id: 2 },
    document: { kind: 'report', shift_id: 3, cashier_id: 2 },
  };

  expect(reportRequests({ period: DEFAULT_PERIOD, cashierId: id(2), shiftId: id(3) })).toEqual(expected);
  expect(reportRequests({ period: custom, cashierId: id(2), shiftId: id(3) })).toEqual(expected);
  expect(reportRequests({ period: { ...DEFAULT_PERIOD, preset: 'this_month' }, ...none, shiftId: id(3) })).toEqual({
    params: { shift_id: 3 },
    document: { kind: 'report', shift_id: 3 },
  });
});

test('the screen and the paper ask for the same report', () => {
  const choices = [
    { period: DEFAULT_PERIOD, ...none },
    { period: { ...DEFAULT_PERIOD, preset: 'allTime' as const }, cashierId: id(2), shiftId: null },
    { period: DEFAULT_PERIOD, cashierId: id(2), shiftId: id(3) },
  ];
  for (const choice of choices) {
    const requests = reportRequests(choice);
    expect(requests?.document).toEqual({ kind: 'report', ...requests?.params });
  }
});

test('an unfinished custom range asks for nothing, but a shift needs no range', () => {
  const unfinished: Period = { ...DEFAULT_PERIOD, preset: 'custom' };
  expect(reportRequests({ period: unfinished, ...none })).toBeNull();
  expect(reportRequests({ period: unfinished, cashierId: id(2), shiftId: null })).toBeNull();
  expect(reportRequests({ period: unfinished, cashierId: null, shiftId: id(3) })).toEqual({
    params: { shift_id: 3 },
    document: { kind: 'report', shift_id: 3 },
  });
});
