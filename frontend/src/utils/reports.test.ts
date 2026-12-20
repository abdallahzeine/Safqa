import { expect, test } from 'vitest';
import { idSchema, parseCommandOutput, wireMoneySchema, type SalesReport } from '../api/contracts';
import { DEFAULT_PERIOD, type Period } from './period';
import { reportLines, reportRequests } from './reports';

const report: SalesReport = parseCommandOutput('sales_report', {
  period_label: 'today',
  from_date: '2026-11-23T21:00:00.000000Z',
  to_date: '2026-11-24T20:59:59.999999Z',
  summary: {
    total_sales: '14500.00',
    order_count: 4,
    average_order: '3625.00',
    total_items_sold: 4,
    total_paid: '9250.25',
    total_remaining: '5249.75',
  },
  cancelled: { count: 1, total: '4000.00' },
  returns: { count: 1, total: '4000.00', debt_reduced: '0.00', cash: '4000.00', card: '0.00', other: '0.00' },
  net_sales: '10500.00',
  best_sellers: [],
  split: { cash: '5250.25', card: '4000.00', other: '0.00', pay_later: '5249.75' },
  by_status: { paid: '8000.00', partial: '4000.00', debt: '2500.00' },
  collections: { debt_payments: '0.00', sale_payments: '250.25', total: '250.25' },
  manual_debts: { count: 0, total: '0.00' },
  cashier: null,
  shift: null,
  by_cashier: [],
  cashiers: [],
});

test('reports checkout and debt collections in cents, omitting zero other payments', () => {
  expect(reportLines(report)).toEqual([
    { key: 'cash', cents: 525025 },
    { key: 'card', cents: 400000 },
    { key: 'later', cents: 524975 },
    { key: 'collected', cents: 25025 },
  ]);
});

test('lists positive other payments after card', () => {
  const withOther: SalesReport = {
    ...report,
    split: { ...report.split, other: wireMoneySchema.parse('10.00') },
  };

  expect(reportLines(withOther)).toEqual([
    { key: 'cash', cents: 525025 },
    { key: 'card', cents: 400000 },
    { key: 'other', cents: 1000 },
    { key: 'later', cents: 524975 },
    { key: 'collected', cents: 25025 },
  ]);
});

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
