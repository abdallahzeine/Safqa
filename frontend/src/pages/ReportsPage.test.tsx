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

// React checks for repeated keys only when it updates a list in a browser, which these tests do not
// run. So the keys the page gives its table rows are read as the rows are built.
const rowKeys = vi.hoisted(() => ({ seen: [] as unknown[] }))
vi.mock('react/jsx-dev-runtime', async importOriginal => {
  const runtime = await importOriginal<typeof import('react/jsx-dev-runtime')>()
  return {
    ...runtime,
    jsxDEV: (type: unknown, props: unknown, key: unknown, ...rest: unknown[]) => {
      if (type === 'tr' && key !== undefined) rowKeys.seen.push(key)
      return (runtime.jsxDEV as (...args: unknown[]) => unknown)(type, props, key, ...rest)
    },
  }
})

vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../utils/reports', async importOriginal => ({
  ...(await importOriginal<typeof import('../utils/reports')>()),
  reportRequests: () => shown.requests,
}))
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

test('best sellers that share a size id because a name was changed each get their own row key', () => {
  // The size 3 was called "Small" earlier in the period and "Mini" later: two rows, one size id.
  // The product 5 was renamed too, and a size sold before it was given an id has none.
  const renamed = {
    ...tuesday,
    summary: { ...tuesday.summary, total_items_sold: 9 },
    by_cashier: [],
    best_sellers: [
      { product_id: 5, product_name: 'Tea', variant_id: 3, variant_name: 'Small', quantity_sold: 4, revenue: '8.00' },
      { product_id: 5, product_name: 'Tea', variant_id: 3, variant_name: 'Mini', quantity_sold: 3, revenue: '6.00' },
      { product_id: 5, product_name: 'Chai', variant_id: 3, variant_name: 'Mini', quantity_sold: 2, revenue: '4.00' },
      { product_id: 5, product_name: 'Tea', variant_id: null, variant_name: 'Small', quantity_sold: 1, revenue: '2.00' },
    ],
  }
  rowKeys.seen.length = 0

  const html = page(english, renamed)

  expect(html).toContain('Tea (Small)')
  expect(html).toContain('Tea (Mini)')
  expect(html).toContain('Chai (Mini)')
  expect(rowKeys.seen).toHaveLength(4)
  expect(new Set(rowKeys.seen).size).toBe(4)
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

// What a person reads: the markup removed and the spaces squeezed.
const words = (html: string) => html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ')
const busy = {
  ...tuesday,
  summary: { ...tuesday.summary, total_sales: '500.00', order_count: 4, average_order: '125.00', total_items_sold: 6 },
  cancelled: { count: 1, total: '80.00' },
  returns: { ...tuesday.returns, total: '120.00', cash: '120.00' },
  net_sales: '380.00',
  by_cashier: [],
}

test('net sales comes first, with how it is reached under it', () => {
  const text = words(page(english, busy))

  // The cancelled orders are not in total sales, so they are not taken off a second time.
  expect(text).toContain('Net sales 380.00 USD Total sales revenue 500.00 USD less returns and cancellations 120.00 USD')
  expect(text.indexOf('Net sales')).toBeLessThan(text.indexOf(en.reports.totalRevenue))
  // Said once, not again in the returns panel.
  expect(text.split('Net sales')).toHaveLength(2)
  expect(text).toContain('Total orders 4')
})

test('with nothing taken off there is no sum under net sales', () => {
  const clean = { ...busy, returns: { ...tuesday.returns, count: 0, total: '0.00', cash: '0.00' }, net_sales: '500.00' }

  expect(words(page(english, clean))).not.toContain('less returns')
})

test('net sales below zero keeps its sign, isolated from the Arabic around it', () => {
  expect(page(english)).toContain('<bdi>-100.00 USD</bdi>')

  const text = words(page(arabic))
  expect(text).toContain('صافي المبيعات')
  // Nothing was sold that day, so only what was taken off is listed.
  expect(text).toContain('ناقص المرتجعات والإلغاءات')
  expect(text).not.toMatch(/إجمالي المبيعات [^ ]+ USD ناقص/)
})
