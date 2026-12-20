import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import RegisterPage from './RegisterPage'

// The page loads the drawer (it starts as an empty drawer) and the movements (they start as []).
// These tests hand it an open drawer and look at what it draws for a cashier and for the owner,
// which questions it asks, and what its buttons do.
const shown = vi.hoisted(() => ({
  isAdmin: false,
  drawer: null as unknown,
  // The movements the page lists (the other `useLoad`, whose first value is an array).
  movements: [] as unknown[],
  // The functions the page gave `useLoad` for the drawer (not for the movements).
  loads: [] as Array<() => Promise<unknown>>,
  // Every `Button` the page drew, with what it does when pressed.
  presses: [] as Array<{ label: ReactNode; onClick: (() => void) | undefined }>,
  printed: [] as unknown[],
  getCurrent: undefined as unknown as (input: unknown) => Promise<unknown>,
}))

vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: shown.isAdmin, recorder: null }),
}))
vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/OpenDrawerForm', () => ({ default: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))
vi.mock('../components/useToast', () => ({ useToast: () => ({ notify: () => {} }) }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({
    failure: null,
    isPrinting: () => false,
    print: async (input: unknown) => { shown.printed.push(input) },
    dismissFailure: () => {},
  }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  Button: ({ children, onClick, disabled }: { children: ReactNode; onClick?: () => void; disabled?: boolean }) => {
    shown.presses.push({ label: children, onClick })
    return <button type="button" disabled={disabled}>{children}</button>
  },
}))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../hooks', () => ({
  useLoad: (load: () => Promise<unknown>, initial: unknown) => {
    if (!Array.isArray(initial)) shown.loads.push(load)
    return { data: Array.isArray(initial) ? shown.movements : shown.drawer, loading: false, error: null, reload: async () => {} }
  },
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return {
    ...original,
    api: {
      ...original.api,
      getCurrentRegister: (input: unknown) => shown.getCurrent(input),
      allRegisterSessions: async () => [],
    },
  }
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

const openDrawer = {
  id: 7,
  status: 'open',
  opened_at: '2026-11-22T06:00:00.000000Z',
  closed_at: null,
  opening_float: '100.00',
  opening_difference: null,
  closing_count: null,
  expected_total: null,
  difference: null,
  opened_by: 1,
  opened_by_username: 'owner',
  closed_by: null,
  closed_by_username: null,
  opening_note: '',
  closing_note: '',
}

const closedDrawer = {
  ...openDrawer,
  id: 6,
  status: 'closed',
  closed_at: '2026-11-21T18:00:00.000000Z',
  closing_count: '80.00',
  expected_total: '80.00',
  difference: '0.00',
  closed_by: 1,
  closed_by_username: 'owner',
}

// What Rust works out for the open drawer. The expected cash is not the sum of the parts on purpose,
// so a page that added the parts up itself would show another number than the one Rust sent.
const summary = {
  opening: '100.00',
  sales_cash_total: '40.00',
  sales_cash_count: 2,
  debt_cash_total: '15.50',
  debt_cash_count: 1,
  cash_in_total: '20.00',
  cash_out_total: '5.00',
  expected: '123.45',
  counted: null,
  difference: null,
}

beforeEach(() => {
  shown.drawer = { session: openDrawer, summary, last_counted_total: null, history: [openDrawer] }
  shown.movements = []
  shown.loads = []
  shown.presses = []
  shown.printed = []
  shown.getCurrent = vi.fn(async () => ({ session: openDrawer, summary, last_counted_total: null }))
})

function page(language: LanguageContextValue = english): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <RegisterPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )
}

// The text of every button on the page.
function buttons(html: string): string[] {
  return [...html.matchAll(/<button[^>]*>([^<]*)<\/button>/g)].map(([, text]) => text)
}

test('a cashier sees Cash in and Close but no Cash out on an open drawer', () => {
  shown.isAdmin = false

  const shownButtons = buttons(page())

  expect(shownButtons).toContain(en.register.cashIn)
  expect(shownButtons).toContain(en.register.closeRegister)
  expect(shownButtons).not.toContain(en.register.cashOut)
})

test('the owner sees Cash in, Cash out and Close on an open drawer', () => {
  shown.isAdmin = true

  const shownButtons = buttons(page())

  expect(shownButtons).toContain(en.register.cashIn)
  expect(shownButtons).toContain(en.register.cashOut)
  expect(shownButtons).toContain(en.register.closeRegister)
})

test('the owner asks for the drawer with its running cash, and the page keeps what Rust sends', async () => {
  shown.isAdmin = true
  page()

  const loaded = await shown.loads[0]()

  expect(shown.getCurrent).toHaveBeenCalledWith({ blind: false })
  expect(loaded).toMatchObject({ session: openDrawer, summary })
})

test('a cashier asks for the blind drawer', async () => {
  shown.isAdmin = false
  page()

  await shown.loads[0]()

  expect(shown.getCurrent).toHaveBeenCalledWith({ blind: true })
})

test("the owner's open drawer shows the expected cash now, as Rust worked it out, and its parts", () => {
  shown.isAdmin = true

  const html = page()

  expect(html).toContain(en.register.expectedNow)
  expect(html).toContain('123.45 USD')
  for (const [label, amount] of [
    [en.register.salesCash, '40.00 USD'],
    [en.register.debtCash, '15.50 USD'],
    [en.register.cashIn, '20.00 USD'],
    [en.register.cashOut, '5.00 USD'],
  ]) {
    expect(html).toMatch(new RegExp(`${label}</div><div[^>]*>${amount}</div>`))
  }
})

test('the page tells the owner that cash out holds the cash refunds', () => {
  shown.isAdmin = true

  expect(page()).toContain(en.register.cashOutNote)
})

test('a cashier counting an open drawer sees no expected cash and none of its parts', () => {
  shown.isAdmin = false
  // Rust never sends a cashier the summary. Even if it did, the page would not show it.
  const html = page()

  expect(html).not.toContain(en.register.expectedNow)
  expect(html).not.toContain('123.45')
  expect(html).not.toContain(en.register.cashOutNote)
  // What a cashier saw before is still there.
  expect(html).toContain(en.register.opening)
  expect(html).toContain('100.00 USD')
})

test('the owner can print the open drawer, and it prints that drawer\'s close-out', () => {
  shown.isAdmin = true
  const html = page()

  expect(buttons(html)).toContain(en.register.printOpenReport)
  shown.presses.find((press) => press.label === en.register.printOpenReport)!.onClick!()

  expect(shown.printed).toEqual([{ kind: 'closeout', id: 7 }])
})

test('a cashier has no button to print the open drawer', () => {
  shown.isAdmin = false

  expect(buttons(page())).not.toContain(en.register.printOpenReport)
})

test('with no drawer open the owner sees neither the expected cash nor the print button', () => {
  shown.isAdmin = true
  shown.drawer = { session: null, summary: null, last_counted_total: '80.00', history: [closedDrawer] }

  const html = page()

  expect(html).not.toContain(en.register.expectedNow)
  expect(buttons(html)).not.toContain(en.register.printOpenReport)
})

test('in Arabic the owner sees the expected cash and the print button in Arabic', () => {
  shown.isAdmin = true

  const html = page(arabic)

  expect(html).toContain(ar.register.expectedNow)
  expect(html).toContain(ar.register.cashOutNote)
  expect(buttons(html)).toContain(ar.register.printOpenReport)
  expect(html).not.toContain(en.register.expectedNow)
})

// A refund of the sale that is receipt 26 though it is row 11, as it is after a restore.
const refund = {
  id: 31,
  session: 7,
  kind: 'cash_out',
  amount: '10.00',
  reason: 'Refund for sale #26',
  sale: 11,
  order_number: 26,
  sale_payment: null,
  debt_payment: null,
  method: 'cash',
  created_by: 1,
  occurred_at: '2026-11-22T07:00:00.000000Z',
}
const bags = { ...refund, id: 30, reason: 'Bags', sale: null, order_number: null, amount: '3.00' }

// The text of each Related cell (the last one of a movement's row), tags taken off.
function relatedCells(html: string): string[] {
  return [...html.matchAll(/<td class="font-mono text-xs">(.*?)<\/td>/g)].map(([, cell]) => cell.replace(/<[^>]*>/g, ''))
}

test('the movements table names a sale by its receipt number, not its row number', () => {
  shown.isAdmin = true
  shown.movements = [refund, bags]

  const html = page()

  expect(relatedCells(html)).toEqual(['#26', '—'])
  expect(html).not.toContain('#11')
})

test('in Arabic the receipt number in the movements table is isolated left to right', () => {
  shown.isAdmin = true
  shown.movements = [refund]

  const html = page(arabic)

  expect(html).toContain('<bdi dir="ltr">#26</bdi>')
  expect(html).not.toContain('#11')
})
