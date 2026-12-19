import { expect, test } from 'vitest'
import { priceProblem } from './priceProblem.ts'

test('validates required, numeric, decimal precision, positivity, and maximum price', () => {
  expect(priceProblem('')).toBe('required')
  expect(priceProblem('abc')).toBe('not_number')
  expect(priceProblem('\u200F')).toBe('not_number')
  expect(priceProblem('1.234')).toBe('too_many_decimals')
  expect(priceProblem('٢٥٫٥٥٥')).toBe('too_many_decimals')
  expect(priceProblem('0')).toBe('not_positive')
  expect(priceProblem('٠')).toBe('not_positive')
  expect(priceProblem('-1')).toBe('not_positive')
  expect(priceProblem('-٥')).toBe('not_positive')
  expect(priceProblem('99999999999')).toBe('too_big')
  expect(priceProblem('٩٩٩٩٩٩٩٩٩٩٩')).toBe('too_big')
  expect(priceProblem('1,5')).toBe('not_number')
  expect(priceProblem('7500.50')).toBeNull()
  expect(priceProblem('٧٥٠٠٫٥٠')).toBeNull()
  expect(priceProblem('١٬٢٣٤٫٥٠')).toBeNull()
})
