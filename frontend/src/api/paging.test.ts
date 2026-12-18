// The shape every paged command shares: `limit` and `offset` in, `{ rows, next_offset }` out.
import { expect, test } from 'vitest'
import { z } from 'zod'
import { commandSchemas, page } from './contracts'

const numbers = page(z.number())

test('a page holds its rows and where the next one starts, or null on the last page', () => {
  expect(numbers.parse({ rows: [4, 5], next_offset: 2 })).toEqual({ rows: [4, 5], next_offset: 2 })
  expect(numbers.parse({ rows: [], next_offset: null })).toEqual({ rows: [], next_offset: null })
})

test('a page refuses a missing or odd next_offset, extra keys and rows of the wrong kind', () => {
  expect(numbers.safeParse({ rows: [1] }).success).toBe(false)
  expect(numbers.safeParse({ next_offset: null }).success).toBe(false)
  for (const next_offset of [-1, 1.5, 2 ** 32, '3', undefined]) {
    expect(numbers.safeParse({ rows: [1], next_offset }).success, String(next_offset)).toBe(false)
  }
  expect(numbers.safeParse({ rows: [1], next_offset: null, total: 9 }).success).toBe(false)
  expect(numbers.safeParse({ rows: ['a'], next_offset: null }).success).toBe(false)
})

const salesInput = commandSchemas.sales_list.input

test('sales_list takes a limit from 1 to 200 and an offset from 0 up, both optional', () => {
  expect(salesInput.safeParse({}).success).toBe(true)
  for (const limit of [1, 50, 200]) expect(salesInput.safeParse({ limit }).success, `limit ${limit}`).toBe(true)
  for (const offset of [0, 50, 2 ** 32 - 1]) expect(salesInput.safeParse({ offset }).success, `offset ${offset}`).toBe(true)
  expect(salesInput.safeParse({ preset: 'allTime', search: 'ali', status: 'debt', limit: 50, offset: 100 }).success).toBe(true)
})

test('sales_list refuses a limit or offset outside those bounds and any other key', () => {
  for (const limit of [0, 201, -1, 1.5, '50']) expect(salesInput.safeParse({ limit }).success, `limit ${limit}`).toBe(false)
  for (const offset of [-1, 1.5, 2 ** 32, '0']) expect(salesInput.safeParse({ offset }).success, `offset ${offset}`).toBe(false)
  expect(salesInput.safeParse({ page: 2 }).success).toBe(false)
  // The period rule still holds beside the paging fields.
  expect(salesInput.safeParse({ preset: 'today', from_date: '2026-12-01', limit: 5 }).success).toBe(false)
})

const salesOutput = commandSchemas.sales_list.output

test('a sales page carries a summary on the first page and null on the others', () => {
  const first = { rows: [], next_offset: null, summary: { order_count: 0, total_sales: '0.00' } }
  expect(salesOutput.parse(first)).toEqual(first)
  const later = { rows: [], next_offset: null, summary: null }
  expect(salesOutput.parse(later)).toEqual(later)
})

test('a sales page refuses a missing or malformed summary', () => {
  expect(salesOutput.safeParse({ rows: [], next_offset: null }).success).toBe(false)
  for (const summary of [
    { order_count: 1 },
    { order_count: -1, total_sales: '1.00' },
    { order_count: 1.5, total_sales: '1.00' },
    { order_count: 1, total_sales: '1.5' },
    { order_count: 1, total_sales: 1 },
    { order_count: 1, total_sales: '1.00', average: '1.00' },
  ]) {
    expect(salesOutput.safeParse({ rows: [], next_offset: null, summary }).success, JSON.stringify(summary)).toBe(false)
  }
})

const item = {
  id: 80, sale: 41, product: 5, product_name: 'Tea', variant: 3, variant_name: 'Large',
  unit_price: '10.00', quantity: 2, line_total: '20.00',
}
const when = '2026-11-22T10:15:00.000000Z'
const debtEntry = {
  kind: 'debt', id: 4, amount: '20.00', occurred_at: when, remaining_balance: '20.00', status: 'open',
  sale_id: 41, order_number: 12, notes: '',
}
const ledger = (entries: unknown[]) => ({
  customer_name: 'Ali', entries, total_remaining: '20.00', debt_count: 1, payment_count: 0,
})
const ledgerOutput = commandSchemas.customer_ledger.output

test('a ledger debt carries the items of its sale, or an empty list', () => {
  expect(ledgerOutput.parse(ledger([{ ...debtEntry, items: [item] }])).entries[0]).toMatchObject({ items: [item] })
  expect(ledgerOutput.parse(ledger([{ ...debtEntry, sale_id: null, order_number: null, items: [] }])).entries).toHaveLength(1)
})

test('a ledger debt without items, with a malformed item, or a payment with items is refused', () => {
  expect(ledgerOutput.safeParse(ledger([debtEntry])).success).toBe(false)
  expect(ledgerOutput.safeParse(ledger([{ ...debtEntry, items: [{ ...item, quantity: 0 }] }])).success).toBe(false)
  expect(ledgerOutput.safeParse(ledger([{ ...debtEntry, items: [{ ...item, extra: 1 }] }])).success).toBe(false)
  const payment = {
    kind: 'payment', id: 9, amount: '5.00', occurred_at: when, method: 'cash', debt_id: 4, recorded_by: 1,
  }
  expect(ledgerOutput.safeParse(ledger([payment])).success).toBe(true)
  expect(ledgerOutput.safeParse(ledger([{ ...payment, items: [] }])).success).toBe(false)
})
