import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { availableRefunds, refundAmounts, remainingItems } from './returnAmounts'

const TIME = '2026-11-22T10:15:00.000000Z'

function makeSale(overrides: Record<string, unknown> = {}) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: 1,
      order_number: 1,
      occurred_at: TIME,
      total: '50.00',
      status: 'paid',
      method: 'cash',
      amount_paid: '50.00',
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      on_credit: false,
      client_reference: '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b',
      notes: '',
      items: [
        { id: 10, sale: 1, product: 1, product_name: 'Tea', variant: 1, variant_name: 'Cup', unit_price: '10.00', quantity: 3, line_total: '30.00' },
        { id: 11, sale: 1, product: 2, product_name: 'Cake', variant: 2, variant_name: 'Slice', unit_price: '10.00', quantity: 2, line_total: '20.00' },
      ],
      payments: [
        { id: 20, sale: 1, amount: '30.00', method: 'cash', occurred_at: TIME, recorded_by: 1, cash_attached: true },
        { id: 21, sale: 1, amount: '15.00', method: 'card', occurred_at: TIME, recorded_by: 1, cash_attached: null },
        { id: 22, sale: 1, amount: '5.00', method: 'other', occurred_at: TIME, recorded_by: 1, cash_attached: null },
      ],
      returns: [
        {
          id: 30,
          is_cancel: false,
          total: '20.00',
          debt_reduced: '0.00',
          refund_cash: '10.00',
          refund_card: '10.00',
          refund_other: '0.00',
          drawer_cash: '10.00',
          reason: 'Returned two',
          actor: 1,
          occurred_at: TIME,
          client_reference: '5d4c3b2a-1f0e-4d9c-8b7a-6f5e4d3c2b1a',
          lines: [
            { item_id: 10, quantity: 1, value: '10.00' },
            { item_id: 11, quantity: 1, value: '10.00' },
          ],
        },
      ],
      ...overrides,
    },
    duplicate: false,
    cash_attached: true,
  }).sale
}

test('refundAmounts reduces debt first, limits cash/card choice, and overflows into other', () => {
  expect(refundAmounts(3500, 1000, { cash: 2000, card: 1500, other: 0 })).toEqual({
    debt: 1000, refund: 2500, minCash: 1000, maxCash: 2000, other: 0,
  })
  expect(refundAmounts(4000, 500, { cash: 1500, card: 1000, other: 1000 })).toEqual({
    debt: 500, refund: 3500, minCash: 1500, maxCash: 1500, other: 1000,
  })
})

test('remainingItems subtracts returned quantities per line and yields zero for cancelled sales', () => {
  const active = remainingItems(makeSale())
  expect(active.map(({ id, returned, available }) => ({ id, returned, available }))).toEqual([
    { id: 10, returned: 1, available: 2 },
    { id: 11, returned: 1, available: 1 },
  ])

  const cancelled = remainingItems(makeSale({ is_cancelled: true }))
  expect(cancelled.map(({ available }) => available)).toEqual([0, 0])
})

test('availableRefunds subtracts prior returns from paid amounts by method', () => {
  expect(availableRefunds(makeSale())).toEqual({
    cash: 2000,
    card: 500,
    other: 500,
  })
})
