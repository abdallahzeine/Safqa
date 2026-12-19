import { afterEach, expect, test } from 'vitest'
import { readShopSettings } from '../settings/shopSettings'
import { currencyLabel, formatAmount, formatCents, formatMoney, setShopCurrency } from './format'
import formatSource from './format.ts?raw'
import currencyLabelsText from '../../src-tauri/tests/fixtures/currency-labels.json?raw'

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

// The cases Rust's `currency_label` (printed and previewed documents) is tested against too.
// A document must name the currency the way the screen does, so a change on one side only fails.
type LabelCase = { stored: string; language: 'ar' | 'en'; screen: string; paper: string }
const labelCases = (JSON.parse(currencyLabelsText) as { cases: LabelCase[] }).cases

test('every currency label in the shared list is what the screen shows after an amount', () => {
  expect(labelCases.length).toBeGreaterThan(20)
  for (const { stored, language, screen } of labelCases) {
    // The screen's own path: the saved setting, cleaned up the way the settings reader does.
    const currency = readShopSettings([{ key: 'currency', value: stored }]).currency
    expect(currencyLabel(language, currency), `${JSON.stringify(stored)} in ${language}`).toBe(screen)
    expect(formatMoney('-12.50', language, currency), `${JSON.stringify(stored)} in ${language}`).toBe(
      `${formatAmount('-12.50', language)} ${screen}`,
    )
  }
})

test('paper differs from the screen only where the receipt font cannot draw the screen symbol', () => {
  const different = labelCases.filter(({ screen, paper }) => screen !== paper)
  expect(different.map(({ stored, language }) => `${stored} ${language}`)).toEqual(['TRY ar'])
})

test('every symbol the screen knows is in the shared list, so Rust is tested against it', () => {
  const table = /ARABIC_CURRENCY_SYMBOLS[^=]*=\s*\{([^}]*)\}/.exec(formatSource)?.[1] ?? ''
  const symbols = [...table.matchAll(/(\w+):\s*'([^']+)'/g)].map(([, code, symbol]) => [code, symbol])
  expect(symbols.length).toBe(10)
  for (const [code, symbol] of symbols) {
    expect(
      labelCases.some(({ stored, language, screen }) => stored === code && language === 'ar' && screen === symbol),
      `${code} ${symbol}`,
    ).toBe(true)
  }
})
