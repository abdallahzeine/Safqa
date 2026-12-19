import { expect, test } from 'vitest'
import { changeOrShort, payInput } from './payInput.ts'
import type { PayForm } from './payInput.ts'

const TOTAL_CENTS = 400000
const empty: PayForm = { received: '', amount: '', partMethod: 'cash' }

test('cash payment requires enough cash received and separates paid from received', () => {
  expect(payInput('cash', TOTAL_CENTS, empty)).toEqual({ error: 'need_amount' })
  expect(payInput('cash', TOTAL_CENTS, { ...empty, received: '3999.99' }))
    .toEqual({ error: 'cash_short', shortCents: 1 })
  expect(payInput('cash', TOTAL_CENTS, { ...empty, received: '5000.01' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '4000.00', cash_received: '5000.01' } })
})

test('card pays the full total and pay later requires a customer with zero paid now', () => {
  expect(payInput('card', TOTAL_CENTS, empty)).toEqual({ ok: { method: 'card', amount_paid: '4000.00' } })
  expect(payInput('later', TOTAL_CENTS, empty)).toEqual({ error: 'need_customer' })
  expect(payInput('later', TOTAL_CENTS, { ...empty, customerId: 8 }))
    .toEqual({ ok: { method: 'cash', amount_paid: '0.00', customer_id: 8 } })
})

test('part payment requires a customer, a valid partial amount, and supports cash or card', () => {
  const sara = { ...empty, customerId: 8 }
  expect(payInput('part', TOTAL_CENTS, { ...empty, amount: '1000.00' })).toEqual({ error: 'need_customer' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '4000.00' })).toEqual({ error: 'part_not_less' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '0' })).toEqual({ error: 'bad_amount' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '12.345' })).toEqual({ error: 'bad_amount' })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '1250.25' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '1250.25', cash_received: '1250.25', customer_id: 8 } })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '1000.00', partMethod: 'card' }))
    .toEqual({ ok: { method: 'card', amount_paid: '1000.00', customer_id: 8 } })
})

test('cash preview returns change, a shortfall, or no amount', () => {
  expect(changeOrShort(TOTAL_CENTS, '5000.01')).toEqual({ changeCents: 100001 })
  expect(changeOrShort(TOTAL_CENTS, '3999.99')).toEqual({ shortCents: 1 })
  expect(changeOrShort(TOTAL_CENTS, 'abc')).toBeNull()
  expect(changeOrShort(2500, '١٠٠')).toEqual({ changeCents: 7500 })
  expect(payInput('cash', 2500, { ...empty, received: '١٠٠' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '25.00', cash_received: '100.00' } })
  expect(payInput('part', TOTAL_CENTS, { ...empty, customerId: 8, amount: '١٬٢٥٠٫٢٥' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '1250.25', cash_received: '1250.25', customer_id: 8 } })
})
