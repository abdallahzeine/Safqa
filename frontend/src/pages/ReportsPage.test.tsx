import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import ReportsPage from './ReportsPage'

// The page asks for one report. These tests hand it the figures Rust sends for a day on which a sale
// of an earlier day was cancelled and a payment of an earlier day was reversed, and look at what it draws.
const shown = vi.hoisted(() => ({ report: null as unknown, requests: { params: {}, document: { kind: 'report' } } }))

vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../utils/reportRequest', () => ({ reportRequests: () => shown.requests }))
// The page loads two things: the report (it starts as null) and the list of shifts (it starts as []).
vi.mock('../hooks', () => ({
  useLoad: (_load: unknown, initial: unknown) => ({
    data: Array.isArray(initial) ? initial : { requests: shown.requests, report: shown.report },
    loading: false, error: null, reload: async () => {},
  }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

// Tuesday: nothing was sold, Monday's 100.00 sale was cancelled (a deduction) and a 20.00 payment
// from Monday was reversed (a negative collection), both by the owner.
const tuesday = {
  period_label: 'custom',
  from_date: '2026-11-22T21:00:00.000000Z',
  to_date: '2026-11-23T20:59:59.999999Z',
  summary: {
    total_sales: '0.00', order_count: 0, average_order: '0.00', total_items_sold: -1,
    total_paid: '0.00', total_remaining: '0.00',
  },
  cancelled: { count: 0, total: '0.00' },
  returns: { count: 1, total: '100.00', debt_reduced: '0.00', cash: '100.00', card: '0.00', other: '0.00' },
  net_sales: '-100.00',
  best_sellers: [],
  split: { cash: '0.00', card: '0.00', other: '0.00', pay_later: '0.00' },
  by_status: {},
  collections: { debt_payments: '-20.00', sale_payments: '0.00', total: '-20.00' },
  manual_debts: { count: 0, total: '0.00' },
  cashier: null,
  shift: null,
  by_cashier: [{
    user_id: 1, username: 'owner', order_count: 0, total_sales: '0.00', return_count: 1, returns_total: '100.00',
    cash_taken: '-20.00', card_taken: '0.00', cash_refunded: '100.00', card_refunded: '0.00',
  }],
  cashiers: [{ id: 1, username: 'owner' }],
}

function page(language: LanguageContextValue, report: unknown = tuesday): string {
  shown.report = parseCommandOutput('sales_report', report)
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <ReportsPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )
}

test('a day that only took things back shows the returns and cancellations and the money taken back', () => {
  const html = page(english)

  expect(html).toContain('Returns and cancellations (1)')
  expect(html).toContain('-100.00 USD')
  expect(html).toContain('-20.00 USD')
  expect(html).not.toContain('Not a money value')
})

test('the cancelled figure says it counts the orders made and cancelled in the period', () => {
  const english_html = page(english)
  const arabic_html = page(arabic)

  expect(english_html).toContain('Orders made and cancelled in this period')
  expect(arabic_html).toContain('طلبات أُنشئت وأُلغيت في هذه الفترة')
  expect(arabic_html).toContain('المرتجعات والإلغاءات (1)')
})

test('the cashier table names the returns and cancels it counts, in both languages', () => {
  expect(page(english)).toContain('Returns and cancellations</th>')
  expect(page(arabic)).toContain('المرتجعات والإلغاءات</th>')
})

test('a day with only a payment taken back still shows its report, not the empty message', () => {
  const onlyReversal = {
    ...tuesday,
    summary: { ...tuesday.summary, total_items_sold: 0 },
    returns: { ...tuesday.returns, count: 0, total: '0.00', cash: '0.00' },
    net_sales: '0.00',
    by_cashier: [{
      ...tuesday.by_cashier[0], return_count: 0, returns_total: '0.00', cash_refunded: '0.00',
    }],
  }

  const html = page(english, onlyReversal)

  expect(html).not.toContain(en.reports.noData)
  expect(html).toContain('-20.00 USD')
})

test('a day with nothing in it still says there is nothing', () => {
  const empty = {
    ...tuesday,
    summary: { ...tuesday.summary, total_items_sold: 0 },
    returns: { count: 0, total: '0.00', debt_reduced: '0.00', cash: '0.00', card: '0.00', other: '0.00' },
    net_sales: '0.00',
    collections: { debt_payments: '0.00', sale_payments: '0.00', total: '0.00' },
    by_cashier: [],
  }

  expect(page(english, empty)).toContain(en.reports.noData)
})
