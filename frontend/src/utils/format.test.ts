import { expect, test } from 'vitest'
import { commandSchemas } from '../api/contracts'
import { readShopSettings } from '../settings/shopSettings'
import { currencyLabel, formatAmount, formatCents, formatMoney, priceRange } from './format'
import formatSource from './format.ts?raw'
import currencyLabelsText from '../../src-tauri/tests/fixtures/currency-labels.json?raw'

test('amounts use Western digits in both languages and show cents only when there are some', () => {
  expect(formatAmount('12000.00')).toBe('12,000')
  expect(formatAmount('12000.50')).toBe('12,000.50')
  expect(formatAmount('0.00')).toBe('0')
  expect(formatAmount('-1000.00')).toBe('-1,000')
  expect(formatAmount('0.05')).toBe('0.05')
  expect(formatAmount('999999999999.99')).toBe('999,999,999,999.99')
  expect(formatAmount('90071992547409.91')).toBe('90,071,992,547,409.91')
  expect(formatMoney('12000.00', 'ar', 'SYP')).toBe('12,000 ل.س')
  expect(formatMoney('-5.07', 'en', 'JOD')).toBe('-5.07 JOD')
})

test('an amount names the currency it is given, cleaned up, by its symbol or its code', () => {
  expect(formatCents(123405, 'ar', ' jod ')).toBe('1,234.05 د.أ')
  expect(formatCents(5, 'en', ' usd ')).toBe('0.05 USD')
})

// The marks Rust prints with: without them a minus sign ends up behind the number, and a currency
// written without Arabic letters ends up on its right.
test('Arabic money is marked only where it would otherwise be drawn in the wrong order', () => {
  expect(formatMoney('-1000.00', 'ar', 'SYP')).toBe('‏⁦-1,000⁩ ل.س')
  expect(formatCents(5, 'ar', 'XOF')).toBe('‏⁦0.05⁩ XOF')
  expect(formatMoney('12.00', 'ar', 'USD')).toBe('‏⁦12⁩ $')
  expect(formatMoney('-1000.00', 'en', 'USD')).toBe('-1,000 USD')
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
  expect(priceRange(product('1.25', [['2.50', true], ['0.75', true]]), 'ar', 'SAR')).toEqual(['0.75 ر.س', '2.50 ر.س'])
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
    const amount = formatAmount('-12.50')
    expect(formatMoney('-12.50', language, currency), `${JSON.stringify(stored)} in ${language}`).toBe(
      language === 'ar' ? `\u200F\u2066${amount}\u2069 ${screen}` : `${amount} ${screen}`,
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
