import { expect, test } from 'vitest'
import { cancelConsequence, type CancelSale } from './cancelConsequence.ts'

type Payment = CancelSale['payments'][number]
const drawer = (amount: string): Payment => ({ amount, method: 'cash', cash_attached: true })
const nothing = { drawerCents: 0, cashCents: 0, cardCents: 0, otherCents: 0 }

test('#20, paid 4000.00 into the drawer: give it back from the drawer, no debt to clear', () => {
  expect(cancelConsequence({ payments: [drawer('4000.00')], remaining: '0.00', customer_name: null }))
    .toEqual({ ...nothing, drawerCents: 400000, clearsDebtOf: null, debtCents: 0 })
})

test('#16, pay later 2500.00 for محمد: nothing to give back, clears his debt of 2,500.00', () => {
  expect(cancelConsequence({ payments: [], remaining: '2500.00', customer_name: 'محمد' }))
    .toEqual({ ...nothing, clearsDebtOf: 'محمد', debtCents: 250000 })
})

test('part sale, 1250.25 cash of 4000.00 for Sara: give back 1,250.25 and clear her 2,749.75', () => {
  expect(cancelConsequence({ payments: [drawer('1250.25')], remaining: '2749.75', customer_name: 'Sara' }))
    .toEqual({ ...nothing, drawerCents: 125025, clearsDebtOf: 'Sara', debtCents: 274975 })
})

test('only cash that went into a drawer is shown as coming out of it', () => {
  const payments: Payment[] = [
    drawer('10.00'),
    { amount: '3.00', method: 'cash', cash_attached: false },
    { amount: '2.00', method: 'cash', cash_attached: null },
    { amount: '4.00', method: 'card', cash_attached: null },
    { amount: '1.00', method: 'other', cash_attached: null },
  ]
  expect(cancelConsequence({ payments, remaining: '0.00', customer_name: null }))
    .toEqual({ drawerCents: 1000, cashCents: 500, cardCents: 400, otherCents: 100, clearsDebtOf: null, debtCents: 0 })
})
