import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import type { CartLine, CheckoutDraft } from '../utils/checkout'
import SalesPage from './SalesPage'

// The keys go through the page's own keydown listener. State is kept between two server renders (see
// test/liveRender.ts), and the effect that adds the listener is kept so a key press can run it.
const state = vi.hoisted(() => ({
  effects: [] as (() => void | (() => void))[],
  lines: [] as unknown[],
  draft: {} as unknown,
  redraw: () => {},
  body: null as unknown,
  run: undefined as unknown as () => Promise<unknown>,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return {
    ...(await importOriginal<typeof import('react')>()),
    ...hooks.hooks,
    useEffect: (effect: () => void) => { state.effects.push(effect) },
  }
})
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: false, recorder: { run: () => state.run() } }),
}))
vi.mock('../cart/CartProvider', () => ({
  useCart: () => ({
    lines: state.lines,
    draft: state.draft,
    add: () => {},
    setQty: () => {},
    setLines: () => {},
    setDraft: (patch: object) => { state.draft = { ...(state.draft as object), ...patch }; state.redraw() },
    clear: () => {
      state.lines = []
      state.draft = { ...(state.draft as object), checkoutOpen: false, checkoutStatus: 'paid', method: 'cash' }
      state.redraw()
    },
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
vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  // The Pay panel is the only dialog these tests open; its form is kept so a test can save the sale.
  Modal: ({ children }: { children: ReactNode }) => { state.body = children; return <dialog>{children}</dialog> },
}))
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

const coffee: CartLine = {
  variant: 10, product: 1, product_name: 'Coffee', variant_name: 'Large', quantity: 2, expected_unit_price: '12.50',
}

const closedPanel: CheckoutDraft = {
  method: 'cash', checkoutOpen: false, checkoutStatus: 'paid', payAmount: '', received: '', partReceived: '',
  customerName: '', clientReference: '', note: '',
}

const draft = () => state.draft as CheckoutDraft

let html = ''
function open(start: Partial<CheckoutDraft> = {}) {
  state.draft = { ...closedPanel, ...start }
  state.redraw = () => {
    live.begin()
    state.effects = []
    state.body = null
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={english}>
        <SalesPage openPrinterSettings={() => {}} openProducts={() => {}} />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(state.redraw)
  state.redraw()
}

/** One key press on the window, heard by the listener of the page as it is drawn now. */
function press(key: string) {
  let listener: ((event: unknown) => void) | undefined
  vi.stubGlobal('window', {
    addEventListener: (_type: string, added: (event: unknown) => void) => { listener = added },
    removeEventListener: () => {},
  })
  state.effects.find(effect => String(effect).includes('keydown'))!()
  const event = {
    key,
    code: /^[0-9]$/.test(key) ? `Digit${key}` : key,
    repeat: false,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    shiftKey: false,
    target: null,
    defaultPrevented: false,
    preventDefault() { this.defaultPrevented = true },
  }
  listener!(event)
  return event
}

beforeEach(() => {
  live.reset()
  state.lines = [coffee]
  state.run = async () => { throw new Error('no sale expected') }
  html = ''
  vi.stubGlobal('HTMLElement', class {})
})

afterEach(() => vi.unstubAllGlobals())

test('F2 opens the Pay panel', () => {
  open()
  expect(html).not.toContain('<dialog')

  expect(press('F2').defaultPrevented).toBe(true)

  expect(draft().checkoutOpen).toBe(true)
  expect(html).toContain('<dialog')
})

test('F2 with the panel open is taken and changes nothing', () => {
  open({ checkoutOpen: true, method: 'card' })
  const before = draft()
  const drawn = html

  expect(press('F2').defaultPrevented).toBe(true)

  expect(draft()).toBe(before)
  expect(html).toBe(drawn)
})

test('key 1 picks cash in the open panel', () => {
  open({ checkoutOpen: true, method: 'card' })

  expect(press('1').defaultPrevented).toBe(true)

  expect(draft()).toMatchObject({ method: 'cash', checkoutStatus: 'paid' })
  expect(html).toMatch(new RegExp(`aria-pressed="true"[^>]*>${en.status.cash}<`))
})

test('F2 still opens the Pay panel while the last receipt shows', async () => {
  state.run = async () => parseCommandOutput('sale_create', {
    sale: {
      id: 1, order_number: 7, occurred_at: '2026-11-22T10:00:00.000000Z', total: '25.00', status: 'paid',
      method: 'card', amount_paid: '25.00', remaining: '0.00', created_by: 1, created_by_username: 'owner',
      is_cancelled: false, on_credit: false, client_reference: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80',
      notes: '', items: [], payments: [], returns: [],
    },
    duplicate: false,
    cash_attached: null,
  })
  open({ checkoutOpen: true, method: 'card' })
  const form = findElement(state.body, element => element.type === 'form')!
  ;(form.props!.onSubmit as (event: { preventDefault: () => void }) => void)({ preventDefault: () => {} })
  await vi.waitFor(() => expect(html).toContain(`${en.sales.lastSale} #7`))

  // The next customer's items are already in the cart.
  state.lines = [coffee]
  state.redraw()
  expect(press('F2').defaultPrevented).toBe(true)

  expect(draft().checkoutOpen).toBe(true)
  expect(html).toContain('<dialog')
  expect(html).toContain(`${en.sales.lastSale} #7`)
})
