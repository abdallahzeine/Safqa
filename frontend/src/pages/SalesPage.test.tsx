import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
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
    partReceived: '',
    customerName: '',
    customerId: undefined,
    clientReference: '',
    note: '',
  } as CheckoutDraft,
  // What the product picker loads (the page asks Rust for active products).
  products: [] as unknown[],
  isAdmin: false,
}))

vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: state.isAdmin, recorder: { run: vi.fn() } }),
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
  useLoad: () => ({ data: state.products, loading: false, error: null, reload: async () => {} }),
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
      <SalesPage openPrinterSettings={() => {}} openProducts={() => {}} />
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
  state.products = []
  state.isAdmin = false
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
    partReceived: '',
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
  expect(modal).toContain('25 USD')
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
  expect(modal).toContain('75 ر.س')
  expect(saveBtn).not.toContain('disabled=""')
})

// The cart above totals 25.00. Part now: 10.00 now, the other 15.00 on Sara's account.
const partNow: Partial<CheckoutDraft> = {
  method: 'cash',
  checkoutStatus: 'partial',
  payAmount: '10.00',
  customerName: 'Sara',
  customerId: 8,
}

function receivedBoxes(markup: string): string[] {
  const labels = [en.checkout.received, en.checkout.handedOver, ar.checkout.received, ar.checkout.handedOver]
    .map(label => label.replace(/[()]/g, '\\$&'))
  return markup.match(new RegExp(`<input\\b[^>]*aria-label="(?:${labels.join('|')})"[^>]*>`, 'g')) ?? []
}

// The panel's one message line, where change or "short" is said.
function messageLine(markup: string): string {
  const match = markup.match(/<p\b[^>]*aria-live="polite"[^>]*>(.*?)<\/p>/)
  expect(match, 'the payment message line').not.toBeNull()
  return match![1]
}

test('part now in cash shows a box for the cash handed over after Amount paid and before the customer', () => {
  state.draft = { ...state.draft, ...partNow }
  const modal = payDialog(renderSales(english))

  const boxes = receivedBoxes(modal)
  expect(boxes).toHaveLength(1)
  expect(boxes[0]).toContain('inputMode="decimal"')
  expect(boxes[0]).toContain('value=""')
  expect(modal.indexOf('aria-label="Amount paid now"')).toBeGreaterThan(-1)
  const handedOver = `aria-label="${en.checkout.handedOver}"`
  expect(modal.indexOf(handedOver)).toBeGreaterThan(modal.indexOf('aria-label="Amount paid now"'))
  expect(modal.indexOf(handedOver)).toBeLessThan(modal.indexOf('type="search"'))
})

test('part now in cash with no cash typed says nothing about change and can be saved', () => {
  state.draft = { ...state.draft, ...partNow }
  const modal = payDialog(renderSales(english))

  expect(messageLine(modal)).toBe('')
  expect(findButton(modal, 'Save')).not.toContain('disabled=""')
})

test('part now in cash shows the change live against the part, not the whole sale', () => {
  state.draft = { ...state.draft, ...partNow, partReceived: '20.00' }
  const modal = payDialog(renderSales(english))

  expect(receivedBoxes(modal)[0]).toContain('value="20.00"')
  // 20.00 handed over for 10.00 now: change 10.00 (not "short" against the 25.00 total).
  expect(messageLine(modal)).toMatch(/^Change\s.*10 USD/)
  expect(messageLine(modal)).not.toContain('short')
  expect(findButton(modal, 'Save')).not.toContain('disabled=""')
})

test('part now in cash with too little cash says how much is short and cannot be saved', () => {
  state.draft = { ...state.draft, ...partNow, partReceived: '4.00' }
  const modal = payDialog(renderSales(english))

  expect(messageLine(modal)).toMatch(/6 USD.*short/)
  expect(findButton(modal, 'Save')).toContain('disabled=""')
})

test('part now in cash with an unreadable cash amount gives the same invalid amount message', () => {
  state.draft = { ...state.draft, ...partNow, partReceived: 'abc' }
  const modal = payDialog(renderSales(english))

  expect(messageLine(modal)).toBe(en.debts.invalidAmount)
  expect(findButton(modal, 'Save')).toContain('disabled=""')
})

test('part now in Arabic shows the change with Arabic digits', () => {
  state.draft = { ...state.draft, ...partNow, payAmount: '١٠', partReceived: '٢٠' }
  const modal = payDialog(renderSales(arabic))

  expect(receivedBoxes(modal)).toHaveLength(1)
  expect(receivedBoxes(modal)[0]).toContain('value="٢٠"')
  expect(messageLine(modal)).toContain('الباقي')
  expect(messageLine(modal)).toContain('10 ر.س')
})

test('part now by card hides the Cash received box and says nothing about cash', () => {
  state.draft = { ...state.draft, ...partNow, method: 'card', partReceived: '20.00' }
  const modal = payDialog(renderSales(english))

  expect(receivedBoxes(modal)).toHaveLength(0)
  expect(modal).toContain('aria-label="Amount paid now"')
  expect(messageLine(modal)).toBe('')
})

test('Pay later and Card show no Cash received box even if part cash was typed before', () => {
  state.draft = { ...state.draft, ...partNow, checkoutStatus: 'debt', partReceived: '20.00' }
  expect(receivedBoxes(payDialog(renderSales(english)))).toHaveLength(0)

  state.draft = { ...state.draft, ...partNow, checkoutStatus: 'paid', method: 'card', partReceived: '20.00' }
  expect(receivedBoxes(payDialog(renderSales(english)))).toHaveLength(0)
})

test('cash typed for the full-cash choice does not show in the part cash box, and the other way round', () => {
  state.draft = { ...state.draft, ...partNow, received: '999', partReceived: '' }
  const part = payDialog(renderSales(english))
  expect(receivedBoxes(part)[0]).toContain('value=""')
  expect(part).not.toContain('999')
  expect(messageLine(part)).toBe('')

  state.draft = {
    ...state.draft, method: 'cash', checkoutStatus: 'paid', payAmount: '', received: '30.00', partReceived: '777',
  }
  const full = payDialog(renderSales(english))
  expect(receivedBoxes(full)).toHaveLength(1)
  expect(receivedBoxes(full)[0]).toContain('value="30.00"')
  expect(full).not.toContain('777')
  expect(messageLine(full)).toMatch(/^Change\s.*5 USD/)
})

test('cart quantity input accepts Arabic text with a numeric keypad', () => {
  const html = renderSales(arabic)
  const qtyInput = html.match(/<input\b[^>]*aria-label="الكمية Coffee \(Large\)"[^>]*>/)
  expect(qtyInput).not.toBeNull()
  expect(qtyInput![0]).toContain('type="text"')
  expect(qtyInput![0]).toContain('inputMode="numeric"')
})

// Rust sends products with their sizes. Tea can be sold; Ghost has no size at all (older data can still hold
// such a row); Juice only has a size that is switched off.
function size(id: number, product: number, name: string, active: boolean) {
  return { id, product, name, price: '3.00', is_active: active, sort_order: 0 }
}
function pickerProduct(id: number, name: string, variants: ReturnType<typeof size>[]) {
  return {
    id, name, category: 'Drinks', price: '3.00', is_active: true,
    created_at: '2026-11-22T10:00:00.000000Z', updated_at: '2026-11-22T10:00:00.000000Z', variants,
  }
}

test('the grid shows a product with an active size, and no card for one that cannot be sold', () => {
  state.products = parseCommandOutput('products_list', [
    pickerProduct(1, 'Tea', [size(11, 1, 'Cup', true)]),
    pickerProduct(2, 'Ghost', []),
    pickerProduct(3, 'Juice', [size(31, 3, 'Bottle', false)]),
  ])
  const html = renderSales(english)

  expect(html).toContain('data-tip="Tea"')
  expect(html).not.toContain('Ghost')
  expect(html).not.toContain('Juice')
  expect(html).not.toContain(en.sales.unavailable)
})

test('the category and All counts only count the products that can be sold', () => {
  state.products = parseCommandOutput('products_list', [
    pickerProduct(1, 'Tea', [size(11, 1, 'Cup', true)]),
    pickerProduct(2, 'Ghost', []),
    pickerProduct(3, 'Juice', [size(31, 3, 'Bottle', false)]),
  ])
  const html = renderSales(english)

  expect(html).toMatch(/Drinks<\/span><span[^>]*>1 item<\/span>/)
  expect(html).toMatch(new RegExp(`${en.sales.allProducts}</span><span[^>]*>1 item</span>`))
})

test('with nothing that can be sold, the grid says there is nothing, not a dead card', () => {
  state.products = parseCommandOutput('products_list', [pickerProduct(2, 'Ghost', [])])
  const html = renderSales(english)

  expect(html).not.toContain('Ghost')
  expect(html).toContain('Nothing here')
})

// What goes on the account, as the Pay panel draws it: the value beside its label.
function accountRow(markup: string, label: string): string | null {
  const escaped = label.replace(/'/g, '&#x27;')
  const match = markup.match(new RegExp(`${escaped}</span><span[^>]*>(?:<bdi[^>]*>)?([^<]*)`))
  return match ? match[1] : null
}

test('the Pay panel says what goes on the account, above the customer', () => {
  state.draft = { ...state.draft, ...partNow }
  const part = payDialog(renderSales(english))
  expect(accountRow(part, en.checkout.goesOnAccount)).toContain('15 USD')
  expect(part.indexOf('Goes on the customer')).toBeGreaterThan(part.indexOf(`aria-label="${en.checkout.handedOver}"`))
  expect(part.indexOf('Goes on the customer')).toBeLessThan(part.indexOf('type="search"'))

  // The line keeps its place while the amount is still being typed.
  state.draft = { ...state.draft, payAmount: '' }
  expect(accountRow(payDialog(renderSales(english)), en.checkout.goesOnAccount)).toBe('—')

  state.draft = { ...state.draft, checkoutStatus: 'debt', customerId: undefined }
  expect(accountRow(payDialog(renderSales(arabic)), ar.checkout.goesOnAccount)).toContain('25 ر.س')

  state.draft = { ...state.draft, checkoutStatus: 'paid', method: 'card' }
  expect(accountRow(payDialog(renderSales(english)), en.checkout.goesOnAccount)).toBeNull()
})

test('a choice with nothing entered yet is not drawn as an error', () => {
  state.draft = { ...state.draft, checkoutStatus: 'debt', method: 'cash' }
  const modal = payDialog(renderSales(english))
  expect(messageLine(modal)).toBe(en.accounts.pick)
  expect(modal).not.toContain('text-error')
})

test('an empty shop offers the owner the way to add products, and the cashier none', () => {
  state.draft = { ...state.draft, checkoutOpen: false }
  state.isAdmin = true
  expect(findButton(renderSales(english), en.sales.goToProducts)).toContain('btn-primary')
  expect(findButton(renderSales(arabic), ar.sales.goToProducts)).toContain('btn-primary')

  state.isAdmin = false
  expect(renderSales(english)).not.toContain(en.sales.goToProducts)

  state.isAdmin = true
  state.products = parseCommandOutput('products_list', [pickerProduct(1, 'Tea', [size(11, 1, 'Cup', true)])])
  expect(renderSales(english)).not.toContain(en.sales.goToProducts)
})

test('the total beside Pay in a narrow window is never truncated: it wraps, and Pay moves down', () => {
  state.draft = { ...state.draft, checkoutOpen: false }
  state.lines = [{ ...state.lines[0], quantity: 1, expected_unit_price: '9999999999.99' }]

  const html = renderSales(english)
  const footer = html.slice(html.indexOf('<footer class="navbar'))

  expect(footer).toContain('9,999,999,999.99 USD')
  expect(footer.slice(0, footer.indexOf('>'))).toContain('flex-wrap')
  expect(footer).not.toContain('truncate')
})
