import { expect, test } from 'vitest'
import { closeDifference } from './closeDifference.ts'

// The drawer should hold 77,500.50 (7750050 cents).
const EXPECTED = 7750050

test('computes shortage, exact match, overage, and rejects empty or non-numeric counts', () => {
  expect(closeDifference('', EXPECTED)).toBeNull()
  expect(closeDifference('abc', EXPECTED)).toBeNull()
  expect(closeDifference('76500.50', EXPECTED)).toEqual({ countedCents: 7650050, differenceCents: -100000 })
  expect(closeDifference('77500.50', EXPECTED)).toEqual({ countedCents: 7750050, differenceCents: 0 })
  expect(closeDifference('78000.50', EXPECTED)).toEqual({ countedCents: 7800050, differenceCents: 50000 })
})
