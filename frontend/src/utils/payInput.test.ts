import { expect, test } from 'vitest'
import { changeOrShort, payInput } from './payInput.ts'
import type { PayForm } from './payInput.ts'

const TOTAL_CENTS = 400000
const empty: PayForm = { received: '', amount: '', partMethod: 'cash' }

test('cash one cent short cannot be saved', () => {
  expect(payInput('cash', TOTAL_CENTS, { ...empty, received: '3999.99' }))
    .toEqual({ error: 'cash_short', shortCents: 1 })
})

test('cash sends the total paid and the amount received separately', () => {
  expect(payInput('cash', TOTAL_CENTS, { ...empty, received: '5000.01' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '4000.00', cash_received: '5000.01' } })
})

test('cash requires a received amount', () => {
  expect(payInput('cash', TOTAL_CENTS, empty)).toEqual({ error: 'need_amount' })
})

test('card pays the total', () => {
  expect(payInput('card', TOTAL_CENTS, empty)).toEqual({ ok: { method: 'card', amount_paid: '4000.00' } })
})

test('pay later needs a customer and pays zero now', () => {
  expect(payInput('later', TOTAL_CENTS, empty)).toEqual({ error: 'need_customer' })
  expect(payInput('later', TOTAL_CENTS, { ...empty, customerId: 8 }))
    .toEqual({ ok: { method: 'cash', amount_paid: '0.00', customer_id: 8 } })
})

test('part cash sends the amount paid as the received amount', () => {
  expect(payInput('part', TOTAL_CENTS, { ...empty, amount: '1250.25', customerId: 8 }))
    .toEqual({ ok: { method: 'cash', amount_paid: '1250.25', cash_received: '1250.25', customer_id: 8 } })
})

test('part payment must be positive and less than the total, with at most two decimals', () => {
  const sara = { ...empty, customerId: 8 }
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '4000.00' })).toEqual({ error: 'part_not_less' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '0' })).toEqual({ error: 'bad_amount' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '12.345' })).toEqual({ error: 'bad_amount' })
})

test('part card sends the amount paid and the customer ID', () => {
  expect(payInput('part', TOTAL_CENTS, { ...empty, amount: '1000.00', customerId: 8, partMethod: 'card' }))
    .toEqual({ ok: { method: 'card', amount_paid: '1000.00', customer_id: 8 } })
})

test('cash preview returns change, a shortfall, or no amount', () => {
  expect(changeOrShort(TOTAL_CENTS, '5000.01')).toEqual({ changeCents: 100001 })
  expect(changeOrShort(TOTAL_CENTS, '3999.99')).toEqual({ shortCents: 1 })
  expect(changeOrShort(TOTAL_CENTS, 'abc')).toBeNull()
})

test('pay later and part payments send the chosen account ID', () => {
  const selected = { ...empty, customerId: 8 }
  expect(payInput('later', TOTAL_CENTS, selected))
    .toEqual({ ok: { method: 'cash', amount_paid: '0.00', customer_id: 8 } })
  expect(payInput('part', TOTAL_CENTS, { ...selected, amount: '1000.00', partMethod: 'card' }))
    .toEqual({ ok: { method: 'card', amount_paid: '1000.00', customer_id: 8 } })
})
