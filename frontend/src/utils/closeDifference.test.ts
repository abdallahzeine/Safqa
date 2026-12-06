import { expect, test } from 'vitest'
import { closeDifference } from './closeDifference.ts'

// The drawer should hold 77,500.50 (7750050 cents).
const EXPECTED = 7750050

test('an empty count is not a count yet', () => {
  expect(closeDifference('', EXPECTED)).toBeNull()
})

test('a count 1,000.00 under the expected amount is a shortage', () => {
  expect(closeDifference('76500.50', EXPECTED)).toEqual({ countedCents: 7650050, differenceCents: -100000 })
})

test('a count equal to the expected amount has no difference', () => {
  expect(closeDifference('77500.50', EXPECTED)).toEqual({ countedCents: 7750050, differenceCents: 0 })
})

test('text that is not an amount is not a count', () => {
  expect(closeDifference('abc', EXPECTED)).toBeNull()
})
