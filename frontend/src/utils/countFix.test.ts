import { expect, test } from 'vitest'
import { canSaveCountFix } from './countFix.ts'

test('enables saving only when the count is valid money and the reason is not blank', () => {
  expect(canSaveCountFix('abc', 'extra zero')).toBe(false)
  expect(canSaveCountFix('', 'extra zero')).toBe(false)
  expect(canSaveCountFix('-5', 'extra zero')).toBe(false)
  expect(canSaveCountFix('150.001', 'extra zero')).toBe(false)
  expect(canSaveCountFix('150.00', '')).toBe(false)
  expect(canSaveCountFix('150.00', '   ')).toBe(false)
  expect(canSaveCountFix('0', 'empty drawer')).toBe(true)
  expect(canSaveCountFix('150.00', 'typed one zero too many')).toBe(true)
})
