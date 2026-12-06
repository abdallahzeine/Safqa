import { expect, test } from 'vitest'
import { badgeClass, isCancelledStatus } from './status'

test('history identifies cancelled legacy sales and shows an error badge for refunds', () => {
  expect(isCancelledStatus('CANCELLED')).toBe(true)
  expect(isCancelledStatus('partial')).toBe(false)
  expect(isCancelledStatus(null)).toBe(false)
  expect(badgeClass('CANCELLED')).toBe('badge badge-soft badge-error')
  expect(badgeClass('cash_out')).toBe('badge badge-soft badge-error')
  expect(badgeClass('card')).toBe('badge badge-soft badge-accent')
  expect(badgeClass('new_backend_status')).toBe('badge badge-soft badge-ghost')
})
