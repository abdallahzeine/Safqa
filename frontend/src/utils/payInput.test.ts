import { expect, test } from 'vitest'
import { changeOrShort, payInput, tenderPreview } from './payInput.ts'
import type { PayForm } from './payInput.ts'

const TOTAL_CENTS = 400000
const empty: PayForm = { received: '', partReceived: '', amount: '', partMethod: 'cash' }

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
    .toStrictEqual({ ok: { method: 'cash', amount_paid: '1250.25', customer_id: 8 } })
  expect(payInput('part', TOTAL_CENTS, { ...sara, amount: '1000.00', partMethod: 'card' }))
    .toEqual({ ok: { method: 'card', amount_paid: '1000.00', customer_id: 8 } })
})

// A sale of 150.00: the customer pays 50.00 now and puts the other 100.00 on their account.
const SALE_CENTS = 15000
const sara: PayForm = { ...empty, customerId: 8, amount: '50.00' }

test('part payment in cash with no cash received typed sends no cash received at all', () => {
  const result = payInput('part', SALE_CENTS, sara)
  expect(result).toStrictEqual({ ok: { method: 'cash', amount_paid: '50.00', customer_id: 8 } })
  // Blank spaces are blank too.
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '   ' }))
    .toStrictEqual({ ok: { method: 'cash', amount_paid: '50.00', customer_id: 8 } })
})

test('part payment in cash sends the cash handed over, so the receipt can show the real change', () => {
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '100.00' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '50.00', cash_received: '100.00', customer_id: 8 } })
  // Exact money is a real tender: change 0.00.
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '50' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '50.00', cash_received: '50.00', customer_id: 8 } })
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '١٠٠' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '50.00', cash_received: '100.00', customer_id: 8 } })
})

test('part payment in cash refuses less cash than the part, and an unreadable amount', () => {
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '40.00' }))
    .toEqual({ error: 'cash_short', shortCents: 1000 })
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '49.99' }))
    .toEqual({ error: 'cash_short', shortCents: 1 })
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: 'abc' })).toEqual({ error: 'bad_amount' })
  expect(payInput('part', SALE_CENTS, { ...sara, partReceived: '12.345' })).toEqual({ error: 'bad_amount' })
})

test('part payment by card never sends cash received, even if some is still typed', () => {
  expect(payInput('part', SALE_CENTS, { ...sara, partMethod: 'card', partReceived: '100.00' }))
    .toStrictEqual({ ok: { method: 'card', amount_paid: '50.00', customer_id: 8 } })
  // The same for a bad or short value left in the box: card does not read it.
  expect(payInput('part', SALE_CENTS, { ...sara, partMethod: 'card', partReceived: '10' }))
    .toStrictEqual({ ok: { method: 'card', amount_paid: '50.00', customer_id: 8 } })
})

test('cash typed for the full-cash choice never becomes the part payment cash, and the other way round', () => {
  expect(payInput('part', SALE_CENTS, { ...sara, received: '200.00' }))
    .toStrictEqual({ ok: { method: 'cash', amount_paid: '50.00', customer_id: 8 } })
  expect(payInput('cash', SALE_CENTS, { ...sara, received: '200.00', partReceived: '60.00' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '150.00', cash_received: '200.00' } })
  expect(payInput('cash', SALE_CENTS, { ...sara, partReceived: '200.00' })).toEqual({ error: 'need_amount' })
})

test('the part amount and the customer are still checked before the cash handed over', () => {
  expect(payInput('part', SALE_CENTS, { ...sara, amount: '', partReceived: '100' })).toEqual({ error: 'need_amount' })
  expect(payInput('part', SALE_CENTS, { ...sara, amount: '150.00', partReceived: '200' })).toEqual({ error: 'part_not_less' })
  expect(payInput('part', SALE_CENTS, { ...sara, customerId: undefined, partReceived: '100' }))
    .toEqual({ error: 'need_customer' })
})

test('tender preview shows change or the shortfall against what is paid now, not against the whole sale', () => {
  // Full cash: against the total.
  expect(tenderPreview('cash', SALE_CENTS, { ...empty, received: '200' })).toEqual({ changeCents: 5000 })
  expect(tenderPreview('cash', SALE_CENTS, { ...empty, received: '100' })).toEqual({ shortCents: 5000 })
  // Part + cash: against the part amount.
  expect(tenderPreview('part', SALE_CENTS, { ...sara, partReceived: '100.00' })).toEqual({ changeCents: 5000 })
  expect(tenderPreview('part', SALE_CENTS, { ...sara, partReceived: '40.00' })).toEqual({ shortCents: 1000 })
  expect(tenderPreview('part', SALE_CENTS, { ...sara, partReceived: '50.00' })).toEqual({ changeCents: 0 })
  // Nothing to show: blank, unreadable, card, a bad part amount, or another choice.
  expect(tenderPreview('part', SALE_CENTS, sara)).toBeNull()
  expect(tenderPreview('part', SALE_CENTS, { ...sara, partReceived: 'abc' })).toBeNull()
  expect(tenderPreview('part', SALE_CENTS, { ...sara, partMethod: 'card', partReceived: '100' })).toBeNull()
  expect(tenderPreview('part', SALE_CENTS, { ...sara, amount: '', partReceived: '100' })).toBeNull()
  expect(tenderPreview('part', SALE_CENTS, { ...sara, amount: '150.00', partReceived: '200' })).toBeNull()
  expect(tenderPreview('card', SALE_CENTS, { ...sara, received: '200', partReceived: '100' })).toBeNull()
  expect(tenderPreview('later', SALE_CENTS, { ...sara, received: '200', partReceived: '100' })).toBeNull()
})

test('cash preview returns change, a shortfall, or no amount', () => {
  expect(changeOrShort(TOTAL_CENTS, '5000.01')).toEqual({ changeCents: 100001 })
  expect(changeOrShort(TOTAL_CENTS, '3999.99')).toEqual({ shortCents: 1 })
  expect(changeOrShort(TOTAL_CENTS, 'abc')).toBeNull()
  expect(changeOrShort(2500, '١٠٠')).toEqual({ changeCents: 7500 })
  expect(payInput('cash', 2500, { ...empty, received: '١٠٠' }))
    .toEqual({ ok: { method: 'cash', amount_paid: '25.00', cash_received: '100.00' } })
  expect(payInput('part', TOTAL_CENTS, { ...empty, customerId: 8, amount: '١٬٢٥٠٫٢٥' }))
    .toStrictEqual({ ok: { method: 'cash', amount_paid: '1250.25', customer_id: 8 } })
})
