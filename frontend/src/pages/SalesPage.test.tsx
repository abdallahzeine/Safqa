import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import type { CartLine, CheckoutDraft } from '../utils/checkout'
import SalesPage from './SalesPage'

const state = vi.hoisted(() => ({
  lines: [] as CartLine[],
  draft: {
    method: 'cash',
    checkoutOpen: true,
    checkoutStatus: 'paid',
    payAmount: '',
    received: '',
    customerName: '',
    customerId: undefined,
    clientReference: '',
    note: '',
  } as CheckoutDraft,
}))

vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: false, recorder: { run: vi.fn() } }),
}))
vi.mock('../cart/CartProvider', () => ({
  useCart: () => ({
    lines: state.lines,
    draft: state.draft,
    add: () => {},
    setQty: () => {},
    setLines: () => {},
    setDraft: () => {},
    clear: () => {},
    persistWarning: false,
    tooLarge: false,
    dismissTooLarge: () => {},
  }),
}))
vi.mock('../components/PendingBanner', () => ({
  usePending: () => ({ ready: true, waiting: [], check: async () => [] }),
}))
vi.mock('../components/useBanner', () => ({
  useBanner: () => ({ showError: () => {}, showWarning: () => {}, clearError: () => {} }),
}))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { autoPrint: false, timeZone: 'UTC' }, loaded: true, failed: false, reload: async () => {} }),
}))
vi.mock('../hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../hooks')>()),
  useLoad: () => ({ data: [], loading: false, error: null, reload: async () => {} }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR', setLanguage: () => {}, toggleLanguage: () => {},
}

function renderSales(ctx: LanguageContextValue): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={ctx}>
      <SalesPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )
}

function payDialog(html: string): string {
  const start = html.indexOf('<dialog')
  const end = html.indexOf('</dialog>', start)
  expect(start).toBeGreaterThan(-1)
  expect(end).toBeGreaterThan(start)
  return html.slice(start, end)
}

function findButton(markup: string, label: string): string {
  const match = markup.match(new RegExp(`<button\\b[^>]*>(?:(?!<\\/button>).)*${label}(?:(?!<\\/button>).)*<\\/button>`))
  expect(match, `button containing "${label}"`).not.toBeNull()
  return match![0]
}

beforeEach(() => {
  state.lines = [
    {
      variant: 10,
      product: 1,
      product_name: 'Coffee',
      variant_name: 'Large',
      quantity: 2,
      expected_unit_price: '12.50',
    },
  ]
  state.draft = {
    method: 'card',
    checkoutOpen: true,
    checkoutStatus: 'paid',
    payAmount: '',
    received: '',
    customerName: '',
    customerId: undefined,
    clientReference: '',
    note: '',
  }
})

test('card mode shows Save, total, active Card state, and English hint', () => {
  const modal = payDialog(renderSales(english))
  const cardBtn = findButton(modal, 'Card')
  const saveBtn = findButton(modal, 'Save')

  expect(cardBtn).toContain('aria-pressed="true"')
  expect(cardBtn).toContain('btn-primary')
  expect(saveBtn).toContain('type="submit"')
  expect(saveBtn).not.toContain('disabled=""')
  expect(modal).toContain('25.00')
  expect(modal).toContain('Save after the card is approved')
})

test('card mode shows Save and Arabic hint', () => {
  const modal = payDialog(renderSales(arabic))
  const cardBtn = findButton(modal, 'بطاقة')
  const saveBtn = findButton(modal, 'حفظ')

  expect(cardBtn).toContain('aria-pressed="true"')
  expect(saveBtn).toContain('type="submit"')
  expect(saveBtn).not.toContain('disabled=""')
  expect(modal).toContain('احفظ بعد قبول البطاقة')
})

test('card mode with an unavailable item keeps Card selectable and disables Save', () => {
  state.lines = [{ ...state.lines[0], unavailable: true }]
  const modal = payDialog(renderSales(english))
  const cardBtn = findButton(modal, 'Card')
  const saveBtn = findButton(modal, 'Save')

  expect(cardBtn).not.toContain('disabled=""')
  expect(saveBtn).toContain('disabled=""')
  expect(modal).not.toContain('Save after the card is approved')
})

test('Arabic cash payment with Arabic digits shows the right change and keeps typed text', () => {
  state.draft = { ...state.draft, method: 'cash', checkoutOpen: true, checkoutStatus: 'paid', received: '١٠٠' }
  const modal = payDialog(renderSales(arabic))
  const saveBtn = findButton(modal, 'حفظ')

  expect(modal).toContain('inputMode="decimal"')
  expect(modal).toContain('value="١٠٠"')
  expect(modal).toContain('٧٥٫٠٠')
  expect(saveBtn).not.toContain('disabled=""')
})

test('cart quantity input accepts Arabic text with a numeric keypad', () => {
  const html = renderSales(arabic)
  const qtyInput = html.match(/<input\b[^>]*aria-label="الكمية Coffee \(Large\)"[^>]*>/)
  expect(qtyInput).not.toBeNull()
  expect(qtyInput![0]).toContain('type="text"')
  expect(qtyInput![0]).toContain('inputMode="numeric"')
})
