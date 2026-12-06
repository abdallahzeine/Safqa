import { expect, test } from 'vitest'
import { priceProblem } from './priceProblem.ts'

test('an empty price is required', () => {
  expect(priceProblem('')).toBe('required')
})

test('letters are not a number', () => {
  expect(priceProblem('abc')).toBe('not_number')
})

test('three decimals are too many', () => {
  expect(priceProblem('1.234')).toBe('too_many_decimals')
})

test('zero and negative prices are not positive', () => {
  expect(priceProblem('0')).toBe('not_positive')
  expect(priceProblem('-1')).toBe('not_positive')
})

test('a price above 9,999,999,999.99 is too big', () => {
  expect(priceProblem('99999999999')).toBe('too_big')
})

test('a normal price has no problem', () => {
  expect(priceProblem('7500.50')).toBeNull()
})
