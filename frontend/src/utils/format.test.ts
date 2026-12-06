import { afterEach, expect, test } from 'vitest'
import { formatAmount, formatCents, formatMoney, setShopCurrency } from './format'

afterEach(() => setShopCurrency('SYP'))

test('receipts show exact grouped cents in English and Arabic', () => {
  expect(formatAmount('1234.05', 'en')).toBe('1,234.05')
  expect(formatAmount('1234.05', 'ar')).toBe('١٬٢٣٤٫٠٥')
  expect(formatAmount('90071992547409.91', 'en')).toBe('90,071,992,547,409.91')
  expect(formatMoney('-5.07', 'en', 'JOD')).toBe('-5.07 JOD')
})

test('selling and change use the saved currency unless the receipt supplies its own', () => {
  setShopCurrency(' jod ')
  expect(formatCents(123405, 'ar')).toBe('١٬٢٣٤٫٠٥ د.أ')
  setShopCurrency('  ')
  expect(formatCents(5, 'en')).toBe('0.05 JOD')
  expect(formatCents(5, 'en', ' usd ')).toBe('0.05 USD')
  expect(formatCents(5, 'ar', 'XOF')).toBe('٠٫٠٥ XOF')
})
