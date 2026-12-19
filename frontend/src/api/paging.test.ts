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

const noneCancelled = { count: 0, total: '0.00' }

test('a sales page carries a summary on the first page and null on the others', () => {
  const first = {
    rows: [], next_offset: null,
    summary: { order_count: 0, total_sales: '0.00', returned_total: '0.00', net_sales: '0.00', cancelled: noneCancelled },
  }
  expect(salesOutput.parse(first)).toEqual(first)
  // Cancelled sales are counted apart from the orders and sales; returns reduce net_sales.
  const withCancelledAndReturns = {
    rows: [], next_offset: null,
    summary: { order_count: 2, total_sales: '150.00', returned_total: '40.00', net_sales: '110.00', cancelled: { count: 1, total: '30.00' } },
  }
  expect(salesOutput.parse(withCancelledAndReturns)).toEqual(withCancelledAndReturns)
  const later = { rows: [], next_offset: null, summary: null }
  expect(salesOutput.parse(later)).toEqual(later)
})

test('a sales page refuses a missing or malformed summary', () => {
  expect(salesOutput.safeParse({ rows: [], next_offset: null }).success).toBe(false)
  for (const summary of [
    { order_count: 1 },
    { order_count: 1, total_sales: '1.00' },
    { order_count: 1, total_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: { count: -1, total: '0.00' } },
    { order_count: 1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: { count: 0, total: '0.5' } },
    { order_count: 1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: { count: 0 } },
    { order_count: -1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1.5, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1, total_sales: '1.5', returned_total: '0.00', net_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1, total_sales: 1, returned_total: '0.00', net_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1, total_sales: '1.00', returned_total: '-1.00', net_sales: '1.00', cancelled: noneCancelled },
    { order_count: 1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.5', cancelled: noneCancelled },
    { order_count: 1, total_sales: '1.00', returned_total: '0.00', net_sales: '1.00', cancelled: noneCancelled, average: '1.00' },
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
  customer_name: 'Ali', entries, debt_count: 1, payment_count: 0, return_count: 0,
  total_debts: '20.00', total_paid: '0.00', total_returned: '0.00', total_remaining: '20.00',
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

test('a ledger return names its debt and sale and says whether it cancelled the sale; the three totals are required', () => {
  // The same shape the Rust ledger sends for a return (src-tauri/tests/debts.rs checks it there).
  const returned = {
    kind: 'return', id: 3, amount: '40.00', occurred_at: when, debt_id: 4, sale_id: 41, order_number: 12, is_cancel: false,
  }
  const withReturn = { ...ledger([returned]), return_count: 1, total_returned: '40.00' }
  expect(ledgerOutput.parse(withReturn).entries[0]).toMatchObject(returned)
  expect(ledgerOutput.safeParse(ledger([{ ...returned, is_cancel: true }])).success).toBe(true)
  for (const broken of [
    { ...returned, is_cancel: undefined },
    { ...returned, order_number: null },
    { ...returned, sale_id: null },
    { ...returned, debt_id: undefined },
    { ...returned, amount: '-40.00' },
    { ...returned, items: [] },
  ]) {
    expect(ledgerOutput.safeParse(ledger([broken])).success, JSON.stringify(broken)).toBe(false)
  }
  for (const missing of ['total_debts', 'total_paid', 'total_returned', 'return_count']) {
    const rest = Object.fromEntries(Object.entries(ledger([])).filter(([key]) => key !== missing))
    expect(ledgerOutput.safeParse(rest).success, missing).toBe(false)
  }
})

// ---- The other paged commands: debts, the activity log and payment history ----

const pagedInputs = {
  debts_list: commandSchemas.debts_list.input,
  audit_list: commandSchemas.audit_list.input,
  payments_history: commandSchemas.payments_history.input,
}

test('debts_list, audit_list and payments_history take a limit from 1 to 200 and an offset from 0 up, both optional', () => {
  for (const [name, input] of Object.entries(pagedInputs)) {
    expect(input.safeParse({}).success, name).toBe(true)
    for (const limit of [1, 50, 200]) expect(input.safeParse({ limit }).success, `${name} limit ${limit}`).toBe(true)
    for (const offset of [0, 50, 2 ** 32 - 1]) expect(input.safeParse({ offset }).success, `${name} offset ${offset}`).toBe(true)
    for (const limit of [0, 201, -1, 1.5, '50']) expect(input.safeParse({ limit }).success, `${name} limit ${limit}`).toBe(false)
    for (const offset of [-1, 1.5, 2 ** 32, '0']) expect(input.safeParse({ offset }).success, `${name} offset ${offset}`).toBe(false)
    expect(input.safeParse({ page: 2 }).success, name).toBe(false)
  }
})

test('the filters each paged command already had still go beside the paging fields', () => {
  expect(pagedInputs.debts_list.safeParse({ search: 'Ali', status: 'open', ordering: '-created_at', limit: 21, offset: 0 }).success).toBe(true)
  expect(pagedInputs.audit_list.safeParse({ action: 'update', entity_type: 'user', user: 1, search: 'x', limit: 50, offset: 50 }).success).toBe(true)
  expect(pagedInputs.payments_history.safeParse({ preset: 'today', method: 'cash', limit: 50 }).success).toBe(true)
  expect(pagedInputs.payments_history.safeParse({ preset: 'today', from_date: '2026-12-01', limit: 5 }).success).toBe(false)
})

const listedDebt = {
  id: 4, customer_name: 'Ali', sale: null, original_amount: '20.00', remaining_balance: '20.00', status: 'open',
  notes: '', created_by: 1, created_at: when, updated_at: when, payments: [],
}
const listedAudit = {
  id: 20, user: 1, username: 'owner', action: 'update', entity_type: 'user',
  entity_id: 14, entity_label: 'Layla', occurred_at: when, details: '{"password_reset":true}',
}
const listedPayment = {
  amount: '3.00', method: 'cash', occurred_at: when, recorded_by: 1, id: 'sale-1', kind: 'sale',
  sale_id: 1, debt_id: null, customer_name: '', order_number: 1, cancelled: false,
}

test('each of the three replies is a page of its own rows and nothing else', () => {
  const replies = {
    debts_list: [commandSchemas.debts_list.output, listedDebt],
    audit_list: [commandSchemas.audit_list.output, listedAudit],
    payments_history: [commandSchemas.payments_history.output, listedPayment],
  } as const
  for (const [name, [output, row]] of Object.entries(replies)) {
    expect(output.safeParse({ rows: [row], next_offset: 1 }).success, `${name} with more to come`).toBe(true)
    expect(output.safeParse({ rows: [row], next_offset: null }).success, `${name} last page`).toBe(true)
    expect(output.safeParse({ rows: [], next_offset: null }).success, `${name} empty`).toBe(true)
    // The old reply, a bare list, is refused: nothing may still expect it.
    expect(output.safeParse([row]).success, `${name} bare list`).toBe(false)
    expect(output.safeParse({ rows: [row] }).success, `${name} no next_offset`).toBe(false)
    expect(output.safeParse({ rows: [row], next_offset: null, summary: null }).success, `${name} extra key`).toBe(false)
    expect(output.safeParse({ rows: [{ ...row, extra: 1 }], next_offset: null }).success, `${name} row with extra key`).toBe(false)
  }
})
