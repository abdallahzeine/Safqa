import { expect, test } from 'vitest'
import { badgeClass, isCancelledStatus } from './status'

test('identifies cancelled statuses case-insensitively and groups badge tones with a fallback', () => {
  expect(isCancelledStatus('CANCELLED')).toBe(true)
  expect(isCancelledStatus('cancelled')).toBe(true)
  expect(isCancelledStatus('partial')).toBe(false)
  expect(isCancelledStatus(null)).toBe(false)

  expect(badgeClass('CANCELLED')).toBe(badgeClass('cash_out'))
  expect(badgeClass('paid')).toBe(badgeClass('settled'))
  expect(badgeClass('card')).not.toBe(badgeClass('CANCELLED'))
  expect(badgeClass('new_backend_status')).toBe(badgeClass(null))
  expect(badgeClass('new_backend_status')).not.toBe(badgeClass('card'))
})

test('a paid-off debt has a tone of its own, not the one of Cash or Card', () => {
  expect(badgeClass('paid_off')).not.toBe(badgeClass('cash'))
  expect(badgeClass('paid_off')).not.toBe(badgeClass('card'))
  expect(badgeClass('paid_off')).not.toBe(badgeClass('new_backend_status'))
})

test('cancelled, paid, card and an unknown status each get their own tone', () => {
  const tones = [badgeClass('cancelled'), badgeClass('paid'), badgeClass('card'), badgeClass('new_backend_status')]
  expect(new Set(tones).size).toBe(tones.length)
})
