import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts.ts'
import { applyPriceChanges, buildSaleInput, cartTotal, checkoutResult, checkoutStatus } from './checkout.ts'
import type { CartLine } from './checkout.ts'

const REFERENCE = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'

function line(variant: number, price: string, quantity: number): CartLine {
  return {
    variant,
    quantity,
    expected_unit_price: price,
    product: variant,
    product_name: `Product ${variant}`,
    variant_name: 'Regular',
  }
}

// A reply as Rust sends it, checked by the real contract.
function reply(duplicate: boolean, cashAttached: boolean | null) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: 1,
      order_number: 1,
      occurred_at: '2026-11-22T10:00:00.000000Z',
      total: '100.00',
      status: 'paid',
      method: 'cash',
      amount_paid: '100.00',
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      client_reference: REFERENCE,
      notes: '',
      items: [],
      payments: [],
      returns: [],
    },
    duplicate,
    cash_attached: cashAttached,
  })
}

test('cartTotal adds every line price times quantity', () => {
  const lines = [line(1, '100.00', 1), line(2, '2.50', 3)]
  expect(cartTotal(lines)).toBe(10750)
})

test('checkoutStatus compares paid with the total', () => {
  expect(checkoutStatus(10000, 10000)).toBe('paid')
  expect(checkoutStatus(10000, 4000)).toBe('partial')
  expect(checkoutStatus(10000, 0)).toBe('debt')
  expect(checkoutStatus(10000, 12000)).toBe('overpaid')
})

test('buildSaleInput sorts lines by variant and includes the validated cash payment', () => {
  const input = buildSaleInput(
    [line(7, '5.00', 2), line(3, '1.50', 1)],
    { method: 'cash', amount_paid: '11.50', cash_received: '20.00' },
    REFERENCE,
  )

  expect(input.lines.map(l => l.variant)).toEqual([3, 7])
  expect(input.lines[0]).toEqual({ variant: 3, quantity: 1, expected_unit_price: '1.50' })
  expect(input.amount_paid).toBe('11.50')
  expect(input.cash_received).toBe('20.00')
  expect(input.client_reference).toBe(REFERENCE)
  expect(input.method).toBe('cash')
})

test('buildSaleInput includes the validated customer name for an unpaid sale', () => {
  const input = buildSaleInput(
    [line(3, '1.50', 1)],
    { method: 'cash', amount_paid: '0.00', customer_name: 'Ali' },
    REFERENCE,
  )

  expect(input.customer_name).toBe('Ali')
})

test('checkoutResult asks for a print only when auto print is on and the sale is new', () => {
  const settings = { autoPrint: true }

  expect(checkoutResult(reply(false, true), settings, false).shouldPrint).toBe(true)
  expect(checkoutResult(reply(true, true), settings, false).shouldPrint).toBe(false)
  expect(checkoutResult(reply(false, true), settings, true).shouldPrint).toBe(false)
})

test('checkoutResult flags a cash sale that missed the drawer', () => {
  const settings = { autoPrint: true }

  expect(checkoutResult(reply(false, false), settings, false).note).toBe('outside_shift')
  expect(checkoutResult(reply(false, true), settings, false).note).toBeNull()
})

test('a rejected sale updates only the changed size and flags the discontinued size', () => {
  const tea = { ...line(3, '1.50', 2), product_name: 'شاي', variant_name: 'كبير' }
  const oldCoffee = line(6, '3.00', 1)
  const cake = line(7, '2.35', 2)
  const changed = parseCommandOutput('variants_list', [
    { id: 3, product: 3, name: 'كبير', price: '1.75', is_active: true, sort_order: 1 },
    { id: 6, product: 6, name: 'Regular', price: '3.00', is_active: false, sort_order: 0 },
  ])
  const updated = applyPriceChanges([tea, oldCoffee, cake], changed)
  expect(updated).toEqual([
    { ...tea, expected_unit_price: '1.75' },
    { ...oldCoffee, unavailable: true },
    cake,
  ])
  expect(tea.expected_unit_price).toBe('1.50')
  expect(cartTotal([updated[0], updated[2]])).toBe(820)
})
