import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { SalePaidRows } from './SalePaidRows'

const TIME = '2026-11-22T10:15:00.000000Z'

type Method = 'cash' | 'card' | 'other'

// A sale as Rust sends it: `method` is what was chosen at checkout, `payments` what was really paid.
function makeSale(method: Method, amountPaid: string, payments: [string, Method][]) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: 1,
      order_number: 1,
      occurred_at: TIME,
      total: '100.00',
      status: 'paid',
      method,
      amount_paid: amountPaid,
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      on_credit: true,
      client_reference: '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b',
      notes: '',
      items: [],
      payments: payments.map(([amount, paidWith], index) => (
        { id: index + 1, sale: 1, amount, method: paidWith, occurred_at: TIME, recorded_by: 1, cash_attached: null }
      )),
      returns: [],
    },
    duplicate: false,
    cash_attached: null,
  }).sale
}

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

// The words the cashier reads, one line each: label and amount, markup removed.
function lines(sale: ReturnType<typeof makeSale>): string[] {
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={english}>
      <SalePaidRows sale={sale} />
    </LanguageContext.Provider>,
  )
  return html.split('</div>').map((line) => line.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()).filter(Boolean)
}

test('a sale paid with one method says which, even when it was saved as another', () => {
  expect(lines(makeSale('cash', '100.00', [['100.00', 'card']]))).toEqual(['Paid (Card) 100.00 USD'])
})

test('a sale paid with two methods shows the total and one smaller line for each method', () => {
  expect(lines(makeSale('cash', '100.00', [['40.00', 'cash'], ['60.00', 'card']]))).toEqual([
    'Paid 100.00 USD',
    'Cash 40.00 USD',
    'Card 60.00 USD',
  ])
})

test('several payments with the same method are one line', () => {
  expect(lines(makeSale('card', '100.00', [['30.00', 'card'], ['70.00', 'card']]))).toEqual(['Paid (Card) 100.00 USD'])
})

test('an old sale with no payment rows shows what it was saved with, and an unpaid one shows no method', () => {
  expect(lines(makeSale('card', '30.00', []))).toEqual(['Paid (Card) 30.00 USD'])
  expect(lines(makeSale('cash', '0.00', []))).toEqual(['Paid 0.00 USD'])
})
