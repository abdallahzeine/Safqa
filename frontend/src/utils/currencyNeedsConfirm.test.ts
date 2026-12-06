import { expect, test } from 'vitest'
import { currencyNeedsConfirm } from './currencyNeedsConfirm.ts'

test('a different currency with sales on record needs a confirmation', () => {
  expect(currencyNeedsConfirm('SYP', 'USD', 18)).toBe(true)
})

test('the same currency needs no confirmation', () => {
  expect(currencyNeedsConfirm('SYP', 'SYP', 18)).toBe(false)
})

test('a different currency in a shop with no sales needs no confirmation', () => {
  expect(currencyNeedsConfirm('SYP', 'USD', 0)).toBe(false)
})
