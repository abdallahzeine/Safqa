import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import HistoryPage from './HistoryPage'

// The page reads its sales from the paged loader. These tests give it two sales and look at what it draws.
const shown = vi.hoisted(() => ({ rows: [] as unknown[] }))

vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ isAdmin: false, recorder: null }) }))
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
    rows: shown.rows, first: null, nextOffset: null, loading: false, loadingMore: false, error: null,
    loadMore: async () => {}, reload: async () => {},
  }),
}))

const TIME = '2026-11-22T10:15:00.000000Z'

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

test('the filter list offers Debt paid off right after Part paid', () => {
  shown.rows = []

  const html = page()

  const part = html.indexOf('<option value="part">Part paid</option>')
  const paidOff = html.indexOf('<option value="paid_off">Debt paid off</option>')
  expect(part).toBeGreaterThan(-1)
  expect(paidOff).toBe(part + '<option value="part">Part paid</option>'.length)
})
