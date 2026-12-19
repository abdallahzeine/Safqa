import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import HistoryPage from './HistoryPage'

// The page reads its sales from the paged loader. These tests give it two sales and look at what it draws.
const shown = vi.hoisted(() => ({ rows: [] as unknown[], first: null as unknown, isAdmin: true }))

vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ isAdmin: shown.isAdmin, recorder: null }) }))
vi.mock('../components/PendingBanner', () => ({
  usePending: () => ({ ready: true, waiting: [], check: async () => {} }),
}))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ clearError: () => {} }) }))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../hooks')>()),
  usePagedLoad: () => ({
    rows: shown.rows, first: shown.first, nextOffset: null, loading: false, loadingMore: false, error: null,
    loadMore: async () => {}, reload: async () => {},
  }),
}))

const TIME = '2026-11-22T10:15:00.000000Z'

beforeEach(() => {
  shown.isAdmin = true
})

function makeSale(order: number, fields: Record<string, unknown>) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: order,
      order_number: order,
      occurred_at: TIME,
      total: '100.00',
      status: 'paid',
      method: 'cash',
      amount_paid: '100.00',
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      on_credit: false,
      client_reference: null,
      notes: '',
      items: [],
      payments: [],
      returns: [],
      ...fields,
    },
    duplicate: false,
    cash_attached: null,
  }).sale
}

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

function page(): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={english}>
      <HistoryPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )
}

// The method badge of the row of one order: the sixth cell.
function methodBadge(html: string, order: number): { text: string; classes: string } {
  const row = html.split('<tr').find((part) => part.includes(`#${order}</span>`))
  const cell = row?.split('<td')[6] ?? ''
  const badge = /<span class="([^"]*)">([^<]*)<\/span>/.exec(cell)
  return { classes: badge?.[1] ?? '', text: badge?.[2] ?? '' }
}

test('a pay-later sale that was paid off by card shows Debt paid off, not Cash', () => {
  shown.rows = [
    makeSale(1, { method: 'cash', on_credit: true, payments: [
      { id: 1, sale: 1, amount: '100.00', method: 'card', occurred_at: TIME, recorded_by: 1, cash_attached: null },
    ] }),
    makeSale(2, { method: 'cash', on_credit: false }),
    makeSale(3, { method: 'card', on_credit: false }),
  ]

  const html = page()

  expect(methodBadge(html, 1).text).toBe('Debt paid off')
  expect(methodBadge(html, 2).text).toBe('Cash')
  expect(methodBadge(html, 3).text).toBe('Card')
})

test('the Debt paid off badge has a colour of its own, not the one of Cash or Card', () => {
  shown.rows = [makeSale(1, { on_credit: true }), makeSale(2, { method: 'cash' }), makeSale(3, { method: 'card' })]

  const html = page()
  const tones = [1, 2, 3].map((order) => methodBadge(html, order).classes)

  expect(new Set(tones).size).toBe(3)
})

test('a credit sale that is not paid yet still shows Pay later or Part paid', () => {
  shown.rows = [
    makeSale(1, { status: 'debt', amount_paid: '0.00', remaining: '100.00', on_credit: true }),
    makeSale(2, { status: 'partial', amount_paid: '40.00', remaining: '60.00', on_credit: true }),
  ]

  const html = page()

  expect(methodBadge(html, 1).text).toBe('Pay later')
  expect(methodBadge(html, 2).text).toBe('Part paid')
})

// The figures above the list: title, value and the small line under it, in the order they are drawn.
function figures(html: string): Array<{ title: string; value: string; desc: string | undefined }> {
  const stat = /<div class="stat-title">([^<]*)<\/div><div class="stat-value[^"]*">([^<]*)<\/div>(?:<div class="stat-desc">([^<]*)<\/div>)?/g
  return [...html.matchAll(stat)].map(([, title, value, desc]) => ({ title, value, desc }))
}

function makeReturn(total: string, is_cancel = false, id = 1) {
  return {
    id, is_cancel, total, debt_reduced: '0.00', refund_cash: total, refund_card: '0.00', refund_other: '0.00',
    drawer_cash: '0.00', reason: 'Wrong item', actor: 1, occurred_at: TIME, client_reference: `ref-${id}`,
    lines: [],
  }
}

function summaryOf(
  order_count: number,
  total_sales: string,
  cancelled: { count: number; total: string },
  returned_total = '0.00',
  net_sales = total_sales,
) {
  return { rows: [], next_offset: null, summary: { order_count, total_sales, returned_total, net_sales, cancelled } }
}

function rowCell(html: string, order: number, index: number): string {
  const row = html.split('<tr').find((part) => part.includes(`#${order}</span>`))
  return row?.split('<td')[index] ?? ''
}

test('a cancelled sale is no order and no sales, and the cancelled ones are counted on their own', () => {
  shown.rows = [makeSale(1, { is_cancelled: true, total: '50.00' })]
  shown.first = summaryOf(0, '0.00', { count: 1, total: '50.00' })

  expect(figures(page())).toEqual([
    { title: 'Orders', value: '0', desc: undefined },
    { title: 'Sales', value: '0.00 USD', desc: undefined },
    { title: 'Orders made and cancelled in this period', value: '1', desc: '50.00 USD' },
  ])
})

test('with a sale kept and one cancelled, the orders and the sales are the kept one', () => {
  shown.rows = [makeSale(1, { total: '150.00' }), makeSale(2, { is_cancelled: true, total: '30.00' })]
  shown.first = summaryOf(1, '150.00', { count: 1, total: '30.00' })

  expect(figures(page())).toEqual([
    { title: 'Orders', value: '1', desc: undefined },
    { title: 'Sales', value: '150.00 USD', desc: undefined },
    { title: 'Orders made and cancelled in this period', value: '1', desc: '30.00 USD' },
  ])
})

test('when nothing was cancelled or returned those figures are hidden', () => {
  shown.rows = [makeSale(1, { total: '150.00' })]
  shown.first = summaryOf(1, '150.00', { count: 0, total: '0.00' })

  expect(figures(page()).map(({ title }) => title)).toEqual(['Orders', 'Sales'])
})

test('returns and cancellations and net sales appear when there is a return', () => {
  shown.rows = [makeSale(1, { total: '100.00', returns: [makeReturn('40.00')] })]
  shown.first = summaryOf(1, '100.00', { count: 0, total: '0.00' }, '40.00', '60.00')

  expect(figures(page())).toEqual([
    { title: 'Orders', value: '1', desc: undefined },
    { title: 'Sales', value: '100.00 USD', desc: undefined },
    { title: 'Returns and cancellations', value: '40.00 USD', desc: undefined },
    { title: 'Net sales', value: '60.00 USD', desc: undefined },
  ])
})

// A day with only a return of an earlier sale: nothing sold, 40.00 taken back, so the net is below zero.
test('a negative net is shown with its minus sign and in the error colour, as Reports shows it', () => {
  shown.rows = []
  shown.first = summaryOf(0, '0.00', { count: 0, total: '0.00' }, '40.00', '-40.00')

  const html = page()

  expect(figures(html)).toEqual([
    { title: 'Orders', value: '0', desc: undefined },
    { title: 'Sales', value: '0.00 USD', desc: undefined },
    { title: 'Returns and cancellations', value: '40.00 USD', desc: undefined },
    { title: 'Net sales', value: '-40.00 USD', desc: undefined },
  ])
  expect(html).toMatch(/<div class="stat-value[^"]*text-error[^"]*">-40\.00 USD<\/div>/)
})

test('the strip says the same words as the Reports page, in Arabic too', () => {
  shown.rows = []
  shown.first = summaryOf(0, '0.00', { count: 1, total: '25.00' }, '40.00', '-40.00')

  const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={arabic}>
      <HistoryPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )

  expect(figures(html).map(({ title }) => title)).toEqual([
    ar.dashboard.totalOrders,
    ar.historyPage.salesTotal,
    'المرتجعات والإلغاءات',
    ar.returns.netSales,
    ar.reports.cancelledInPeriod,
  ])
})

test('a row with returns shows the returned amount next to the total, and cancelled rows do not', () => {
  shown.rows = [
    makeSale(1, { total: '100.00', returns: [makeReturn('40.00')] }),
    makeSale(2, { total: '50.00', returns: [] }),
    makeSale(3, { total: '30.00', is_cancelled: true, returns: [makeReturn('30.00', true, 2)] }),
  ]
  shown.first = summaryOf(2, '150.00', { count: 1, total: '30.00' }, '40.00', '110.00')

  const html = page()
  expect(rowCell(html, 1, 4)).toContain('Returned 40.00 USD')
  expect(rowCell(html, 2, 4)).not.toContain('Returned')
  expect(rowCell(html, 3, 4)).not.toContain('Returned')
})

test('a fully returned credit sale shows Fully returned with a neutral badge, not Debt paid off', () => {
  shown.rows = [
    makeSale(1, { method: 'cash', on_credit: true, status: 'paid', amount_paid: '0.00', total: '100.00', returns: [makeReturn('100.00')] }),
    makeSale(2, { method: 'cash', on_credit: true, status: 'paid', amount_paid: '100.00', total: '100.00', returns: [] }),
  ]
  shown.first = summaryOf(2, '200.00', { count: 0, total: '0.00' }, '100.00', '100.00')

  const html = page()
  expect(methodBadge(html, 1).text).toBe('Fully returned')
  expect(methodBadge(html, 1).classes).toContain('badge-ghost')
  expect(methodBadge(html, 1).classes).not.toContain('badge-success')
  expect(methodBadge(html, 2).text).toBe('Debt paid off')
})

test('the filter list offers Debt paid off right after Part paid', () => {
  shown.rows = []
  shown.first = null

  const html = page()

  const part = html.indexOf('<option value="part">Part paid</option>')
  const paidOff = html.indexOf('<option value="paid_off">Debt paid off</option>')
  expect(part).toBeGreaterThan(-1)
  expect(paidOff).toBe(part + '<option value="part">Part paid</option>'.length)
})

// A cashier counts the drawer blind. The server sends her no totals (summary is null), and the strip
// is not drawn at all, so no dash stands where a total would be.
test('a cashier sees the sales in the list but no money totals above it', () => {
  shown.isAdmin = false
  shown.rows = [makeSale(1, { total: '150.00' }), makeSale(2, { total: '30.00', method: 'card' })]
  shown.first = { rows: [], next_offset: null, summary: null }

  const html = page()

  expect(html).toContain('#1</span>')
  expect(html).toContain('#2</span>')
  expect(figures(html)).toEqual([])
  expect(html).not.toContain('stat-value')
})

test('the owner sees the same list with the totals above it', () => {
  shown.rows = [makeSale(1, { total: '150.00' }), makeSale(2, { total: '30.00', method: 'card' })]
  shown.first = summaryOf(2, '180.00', { count: 0, total: '0.00' })

  expect(figures(page())).toEqual([
    { title: 'Orders', value: '2', desc: undefined },
    { title: 'Sales', value: '180.00 USD', desc: undefined },
  ])
})
