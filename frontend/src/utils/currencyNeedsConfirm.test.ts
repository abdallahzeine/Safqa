import { expect, test } from 'vitest'
import { currencyNeedsConfirm } from './currencyNeedsConfirm.ts'

test('requires confirmation only when changing currency in a shop with existing sales', () => {
  expect(currencyNeedsConfirm('SYP', 'USD', 18)).toBe(true)
  expect(currencyNeedsConfirm('SYP', 'SYP', 18)).toBe(false)
  expect(currencyNeedsConfirm('SYP', 'USD', 0)).toBe(false)
})
