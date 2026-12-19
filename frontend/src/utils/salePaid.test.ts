import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { paidByMethod } from './salePaid.ts'

const TIME = '2026-11-22T10:15:00.000000Z'

type Method = 'cash' | 'card' | 'other'

// A sale as Rust sends it: `method` is what was chosen at checkout, `payments` what was really paid.
function makeSale(method: Method, amountPaid: string, payments: [string, Method][]) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: 1,
      order_number: 1,
      occurred_at: TIME,
      total: '100.00',
      status: 'paid',
      method,
      amount_paid: amountPaid,
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      on_credit: true,
      client_reference: '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b',
      notes: '',
      items: [],
      payments: payments.map(([amount, paidWith], index) => (
        { id: index + 1, sale: 1, amount, method: paidWith, occurred_at: TIME, recorded_by: 1, cash_attached: null }
      )),
      returns: [],
    },
    duplicate: false,
    cash_attached: null,
  }).sale
}

test('a pay-later sale paid off by card is paid by card, whatever method it was saved with', () => {
  const sale = makeSale('cash', '100.00', [['100.00', 'card']])
  expect(paidByMethod(sale)).toEqual([{ method: 'card', cents: 10000 }])
})

test('payments are added up for each method, in the order cash, card, other', () => {
  const sale = makeSale('cash', '100.05', [['0.10', 'card'], ['40.00', 'card'], ['59.90', 'cash'], ['0.05', 'other']])
  expect(paidByMethod(sale)).toEqual([
    { method: 'cash', cents: 5990 },
    { method: 'card', cents: 4010 },
    { method: 'other', cents: 5 },
  ])
})

test('an old sale with no payment rows falls back to its own method for what it says was paid', () => {
  expect(paidByMethod(makeSale('card', '30.00', []))).toEqual([{ method: 'card', cents: 3000 }])
})

test('a sale with nothing paid has no parts', () => {
  expect(paidByMethod(makeSale('cash', '0.00', []))).toEqual([])
})
