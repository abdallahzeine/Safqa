import { expect, test } from 'vitest'
import { debtOwedCents, ledgerItemState } from './ledger'

test('a line of goods is untouched, partly returned or wholly returned', () => {
  expect(ledgerItemState(3, 0)).toBe('none')
  expect(ledgerItemState(3, 1)).toBe('part')
  expect(ledgerItemState(3, 3)).toBe('all')
  expect(ledgerItemState(1, 1)).toBe('all')
})

test('only an open debt still has something owed on it', () => {
  expect(debtOwedCents({ status: 'open', remaining_balance: '190.00' })).toBe(19000)
  expect(debtOwedCents({ status: 'paid', remaining_balance: '0.00' })).toBe(0)
  // The old shop could leave a balance on a debt whose sale was cancelled; it reads as not owed.
  expect(debtOwedCents({ status: 'cancelled', remaining_balance: '54.00' })).toBe(0)
})
