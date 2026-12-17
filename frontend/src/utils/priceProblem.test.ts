import { expect, test } from 'vitest'
import { priceProblem } from './priceProblem.ts'

test('validates required, numeric, decimal precision, positivity, and maximum price', () => {
  expect(priceProblem('')).toBe('required')
  expect(priceProblem('abc')).toBe('not_number')
  expect(priceProblem('1.234')).toBe('too_many_decimals')
  expect(priceProblem('0')).toBe('not_positive')
  expect(priceProblem('-1')).toBe('not_positive')
  expect(priceProblem('99999999999')).toBe('too_big')
  expect(priceProblem('7500.50')).toBeNull()
})
