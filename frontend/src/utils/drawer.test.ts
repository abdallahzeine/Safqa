import { expect, test } from 'vitest'
import { countCheck, movementReason } from './drawer'

test('a typed count is compared with the last count once it is a valid amount', () => {
  expect(countCheck('', '133000.00')).toEqual({ kind: 'empty' })
  expect(countCheck('   ', null)).toEqual({ kind: 'empty' })
  expect(countCheck('abc', '133000.00')).toEqual({ kind: 'invalid' })
  expect(countCheck('-5', null)).toEqual({ kind: 'invalid' })
  expect(countCheck('0', null)).toEqual({ kind: 'ok', cents: 0, difference: null })
  expect(countCheck('130000', '133000.00')).toEqual({ kind: 'ok', cents: 13_000_000, difference: -300_000 })
  expect(countCheck('133000', '133000.00')).toEqual({ kind: 'ok', cents: 13_300_000, difference: 0 })
  expect(countCheck('١٣٣٠٠١', '133000.00')).toEqual({ kind: 'ok', cents: 13_300_100, difference: 100 })
  // The amount the drawer should hold can be below zero.
  expect(countCheck('0', '-5.00')).toEqual({ kind: 'ok', cents: 0, difference: 500 })
})

const own = { kind: 'cash_out', sale: 11, debt_payment: null } as const
const collection = { kind: 'debt_payment', sale: null, debt_payment: 4 } as const

test("the app's own drawer reasons are written in the screen's language", () => {
  for (const [english, arabic] of [
    ['Cancelled sale #26', 'إلغاء البيع #26'],
    ['Returned items from sale #26', 'مرتجع من البيع #26'],
  ]) {
    for (const saved of [english, arabic]) {
      expect(movementReason({ ...own, reason: saved }, 'en')).toBe(english)
      expect(movementReason({ ...own, reason: saved }, 'ar')).toBe(arabic)
    }
  }
  for (const [english, arabic] of [
    ['Debt collection: أحمد', 'تحصيل دين: أحمد'],
    ['Debt collection: Ali: the baker', 'تحصيل دين: Ali: the baker'],
    // The core trims the end, so a collection with no name ends at the colon.
    ['Debt collection:', 'تحصيل دين:'],
  ]) {
    for (const saved of [english, arabic]) {
      expect(movementReason({ ...collection, reason: saved }, 'en')).toBe(english)
      expect(movementReason({ ...collection, reason: saved }, 'ar')).toBe(arabic)
    }
  }
})

test('a reason a person typed, or one the app does not know, shows as saved', () => {
  const typed = { kind: 'cash_out', sale: null, debt_payment: null } as const
  // A reversed payment's movement is linked to the payment, but its reason is typed by the owner.
  const reversal = { kind: 'cash_out', sale: null, debt_payment: 4 } as const
  for (const movement of [typed, reversal]) {
    for (const reason of ['Cancelled sale #26', 'Debt collection: Ali', 'تحصيل دين: أحمد', 'Bags']) {
      expect(movementReason({ ...movement, reason }, 'ar')).toBe(reason)
      expect(movementReason({ ...movement, reason }, 'en')).toBe(reason)
    }
  }
  for (const reason of ['', 'Refund for sale #26', 'Cancelled sale #26 again', 'Cancelled sale #x']) {
    expect(movementReason({ ...own, reason }, 'ar')).toBe(reason)
  }
  expect(movementReason({ ...collection, reason: 'Cancelled sale #26' }, 'ar')).toBe('Cancelled sale #26')
})
