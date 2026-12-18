import { expect, test } from 'vitest'
import { parseCommandOutput, wireMoneySchema, type SalesReport } from '../api/contracts.ts'
import { reportLines } from './reportLines.ts'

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
})

test('reports checkout and debt collections in cents, omitting zero other payments', () => {
  expect(reportLines(report)).toEqual([
    { key: 'cash', cents: 525025 },
    { key: 'card', cents: 400000 },
    { key: 'later', cents: 524975 },
    { key: 'collected', cents: 25025 },
  ])
})

test('lists positive other payments after card', () => {
  const withOther: SalesReport = {
    ...report,
    split: { ...report.split, other: wireMoneySchema.parse('10.00') },
  }

  expect(reportLines(withOther)).toEqual([
    { key: 'cash', cents: 525025 },
    { key: 'card', cents: 400000 },
    { key: 'other', cents: 1000 },
    { key: 'later', cents: 524975 },
    { key: 'collected', cents: 25025 },
  ])
})
