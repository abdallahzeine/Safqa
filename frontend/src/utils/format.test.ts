import { expect, test } from 'vitest'
import { commandSchemas } from '../api/contracts'
import { readShopSettings } from '../settings/shopSettings'
import { currencyLabel, formatAmount, formatCents, formatMoney, priceRange } from './format'
import formatSource from './format.ts?raw'
import currencyLabelsText from '../../src-tauri/tests/fixtures/currency-labels.json?raw'

test('receipts show exact grouped cents in English and Arabic', () => {
  expect(formatAmount('1234.05', 'en')).toBe('1,234.05')
  expect(formatAmount('1234.05', 'ar')).toBe('١٬٢٣٤٫٠٥')
  expect(formatAmount('90071992547409.91', 'en')).toBe('90,071,992,547,409.91')
  expect(formatMoney('-5.07', 'en', 'JOD')).toBe('-5.07 JOD')
})

test('an amount names the currency it is given, cleaned up, by its symbol or its code', () => {
  expect(formatCents(123405, 'ar', ' jod ')).toBe('١٬٢٣٤٫٠٥ د.أ')
  expect(formatCents(5, 'en', ' usd ')).toBe('0.05 USD')
  expect(formatCents(5, 'ar', 'XOF')).toBe('٠٫٠٥ XOF')
})

function product(price: string, sizes: Array<[price: string, active: boolean]>) {
  return commandSchemas.products_list.output.element.parse({
    id: 9, name: 'Tea', category: 'Drinks', price, is_active: true,
    created_at: '2026-11-29T09:30:00.000000Z', updated_at: '2026-11-29T09:30:00.000000Z',
    variants: sizes.map(([sizePrice, is_active], index) => ({
      id: index + 1, product: 9, name: `Size ${index + 1}`, price: sizePrice, is_active, sort_order: index,
    })),
  })
}

test('a product with no active size shows its own price', () => {
  expect(priceRange(product('4.50', []), 'en', 'USD')).toEqual(['4.50 USD'])
  expect(priceRange(product('4.50', [['1.00', false]]), 'en', 'USD')).toEqual(['4.50 USD'])
})

test('one price is shown once, however many active sizes share it', () => {
  expect(priceRange(product('1.25', [['1.25', true]]), 'en', 'USD')).toEqual(['1.25 USD'])
  expect(priceRange(product('1.25', [['1.25', true], ['1.25', true], ['9.00', false]]), 'en', 'USD')).toEqual(['1.25 USD'])
})

test('different active prices show the lowest then the highest, whatever order the sizes come in', () => {
  expect(priceRange(product('1.25', [['2.50', true], ['0.75', true], ['1.25', true], ['9.00', false]]), 'en', 'USD'))
    .toEqual(['0.75 USD', '2.50 USD'])
  expect(priceRange(product('1.25', [['2.50', true], ['0.75', true]]), 'ar', 'SAR')).toEqual(['٠٫٧٥ ر.س', '٢٫٥٠ ر.س'])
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
