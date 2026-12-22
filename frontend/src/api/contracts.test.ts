import { expect, test } from 'vitest'
import { commandSchemas } from './contracts'

const when = '2026-11-22T10:15:00.000000Z'
const item = {
  id: 80, product_name: 'Tea', variant_name: 'Large',
  unit_price: '10.00', quantity: 2, returned_quantity: 0, line_total: '20.00',
}
const ledger = (items: unknown[]) => ({
  customer_name: 'Ali', debt_count: 1, payment_count: 0, return_count: 0,
  total_debts: '20.00', total_paid: '0.00', total_returned: '0.00', total_remaining: '20.00',
  entries: [{
    kind: 'debt', id: 4, amount: '20.00', occurred_at: when, remaining_balance: '20.00', status: 'open',
    sale_id: 41, order_number: 12, notes: '', items,
  }],
})

test('a ledger debt line says how much of it was returned', () => {
  const accepts = (line: unknown) => commandSchemas.customer_ledger.output.safeParse(ledger([line])).success
  expect(accepts(item)).toBe(true)
  expect(accepts({ ...item, returned_quantity: 2 })).toBe(true)
  for (const broken of [
    { ...item, returned_quantity: undefined },
    { ...item, returned_quantity: -1 },
    { ...item, returned_quantity: 3 },
    { ...item, sale: 41 },
  ]) {
    expect(accepts(broken), JSON.stringify(broken)).toBe(false)
  }
})

test('the automatic lock takes 0 for off, or 1 to 60 minutes', () => {
  const accepts = (idle_lock_minutes: string) =>
    commandSchemas.settings_save.input.safeParse({ values: { idle_lock_minutes } }).success
  for (const value of ['0', '1', '9', '10', '59', '60']) expect(accepts(value), value).toBe(true)
  for (const value of ['', '00', '05', '61', '-1', '1.5']) expect(accepts(value), value).toBe(false)
})
