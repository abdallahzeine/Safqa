import { expect, test } from 'vitest'
import { formatCents } from './format.ts'
import currencyLabelsText from '../../src-tauri/tests/fixtures/currency-labels.json?raw'
import { asciiDigits, parseWholeNumber } from './digits.ts'

type LabelCase = { stored: string; language: 'ar' | 'en'; screen: string; paper: string }
const labelCases = (JSON.parse(currencyLabelsText) as { cases: LabelCase[] }).cases

test('asciiDigits converts every Arabic-Indic and Persian digit and the Arabic decimal separator', () => {
  expect(asciiDigits('٠١٢٣٤٥٦٧٨٩')).toBe('0123456789')
  expect(asciiDigits('۰۱۲۳۴۵۶۷۸۹')).toBe('0123456789')
  expect(asciiDigits('٢٥٫٥٠')).toBe('25.50')
  expect(asciiDigits('۳٫۱۴')).toBe('3.14')
  expect(asciiDigits('1٢3.٤5')).toBe('123.45')
})

test('asciiDigits strips only properly grouped thousands separators', () => {
  expect(asciiDigits('١٬٢٣٤٫٠٥')).toBe('1234.05')
  expect(asciiDigits('1,234.50')).toBe('1234.50')
  expect(asciiDigits('١٬٢٣٤٬٥٦٧٫٨٩')).toBe('1234567.89')
  expect(asciiDigits('12,345')).toBe('12345')
  expect(asciiDigits('1,234٫50')).toBe('1234.50')
  expect(asciiDigits('-١٬٢٣٤٫٥٠')).toBe('-1234.50')

  expect(asciiDigits('1,5')).toBe('1,5')
  expect(asciiDigits('١٬٥')).toBe('1٬5')
  expect(asciiDigits('12,34')).toBe('12,34')
  expect(asciiDigits('1234,567')).toBe('1234,567')
  expect(asciiDigits('1,23,456')).toBe('1,23,456')
  expect(asciiDigits(',123')).toBe(',123')
  expect(asciiDigits('123,')).toBe('123,')
  expect(asciiDigits('1,,234')).toBe('1,,234')
  expect(asciiDigits('0,500')).toBe('0,500')
  expect(asciiDigits('01,234')).toBe('01,234')
  expect(asciiDigits('1٬234,567')).toBe('1٬234,567')
  expect(asciiDigits('٥٠٬٢٥')).toBe('50٬25')
})

test('asciiDigits handles pasted screen values with direction marks and known currency labels', () => {
  expect(asciiDigits('\u200F١٬٢٣٤٫٠٥\u00A0ل.س\u200F')).toBe('1234.05')
  expect(asciiDigits('\u2066١٢٫٣٤\u2069')).toBe('12.34')
  expect(asciiDigits('\u200E1,234.05 USD\u200E')).toBe('1234.05')
  expect(asciiDigits('\u061C-٥٫٠٠')).toBe('-5.00')
  expect(asciiDigits('\u202A١٠٠\u202C')).toBe('100')

  for (const { stored, language } of labelCases) {
    const code = stored.trim().toUpperCase()
    if (!['SYP', 'USD', 'EUR', 'SAR', 'AED', 'EGP', 'JOD', 'TRY', 'KWD', 'QAR'].includes(code)) continue
    expect(asciiDigits(formatCents(123405, language, code)), `${code} ${language}`).toBe('1234.05')
  }
})

test('asciiDigits handles empty text and leaves invalid text invalid', () => {
  expect(asciiDigits('')).toBe('')
  expect(asciiDigits('   ')).toBe('')
  expect(asciiDigits('abc')).toBe('abc')
  expect(asciiDigits('12abc')).toBe('12abc')
  expect(asciiDigits('12 USD extra')).toBe('12 USD extra')
  expect(asciiDigits('12usd')).toBe('12usd')
  expect(asciiDigits('12 ABC')).toBe('12 ABC')
  expect(asciiDigits('USD')).toBe('USD')
  expect(asciiDigits('ل.س')).toBe('ل.س')
  expect(asciiDigits('1 234.50')).toBe('1 234.50')
  expect(asciiDigits('12.3.4')).toBe('12.3.4')
})

test('parseWholeNumber accepts Arabic and Persian whole numbers and rejects invalid input', () => {
  expect(parseWholeNumber('٣')).toBe(3)
  expect(parseWholeNumber('۳')).toBe(3)
  expect(parseWholeNumber('١٢')).toBe(12)
  expect(parseWholeNumber('٠')).toBe(0)
  expect(parseWholeNumber('١٬٢٣٤')).toBe(1234)
  expect(parseWholeNumber('\u200F٥\u200F')).toBe(5)

  expect(parseWholeNumber('1,5')).toBeNull()
  expect(parseWholeNumber('١٫٥')).toBeNull()
  expect(parseWholeNumber('-١')).toBeNull()
  expect(parseWholeNumber('')).toBeNull()
  expect(parseWholeNumber('abc')).toBeNull()
  expect(parseWholeNumber('99999999999999999')).toBeNull()
})
