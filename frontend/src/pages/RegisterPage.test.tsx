import type { ReactElement, ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { live } from '../test/liveRender'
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
  // The ones it gave for the movements, the movement questions it asked, and the toasts it showed.
  movementLoads: [] as Array<() => Promise<unknown>>,
  askedMovements: undefined as unknown as (session: number) => Promise<unknown>,
  notified: [] as string[],
  close: undefined as unknown as (...input: unknown[]) => Promise<unknown>,
  // Every `Button` the page drew, with what it does when pressed.
  presses: [] as Array<{ label: ReactNode; onClick: (() => void) | undefined }>,
  printed: [] as unknown[],
  getCurrent: undefined as unknown as (input: unknown) => Promise<unknown>,
  // What sends a cash in/out and a count correction.
  recorder: null as unknown,
  fixCount: undefined as unknown as (...input: unknown[]) => Promise<unknown>,
}))

// The page's state hooks keep their values between two draws (see test/liveRender.ts), so its windows
// can be opened, typed in and submitted through their own handlers.
vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})

vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: shown.isAdmin, recorder: shown.recorder }),
}))
vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/OpenDrawerForm', () => ({ default: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))
vi.mock('../components/useToast', () => ({ useToast: () => ({ notify: (text: string) => { shown.notified.push(text) } }) }))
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
    ;(Array.isArray(initial) ? shown.movementLoads : shown.loads).push(load)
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
      allRegisterMovements: (session: number) => shown.askedMovements(session),
      closeRegister: (...input: unknown[]) => shown.close(...input),
      fixRegisterCount: (...input: unknown[]) => shown.fixCount(...input),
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
  shown.isAdmin = false
  shown.loads = []
  shown.movementLoads = []
  shown.askedMovements = vi.fn(async () => [])
  shown.notified = []
  shown.close = vi.fn(async () => ({
    session: { ...closedDrawer, id: 7 }, duplicate: false,
    summary: { ...summary, expected: '123.45', counted: '120.00', difference: '-3.45' },
  }))
  shown.presses = []
  shown.printed = []
  shown.getCurrent = vi.fn(async () => ({ session: openDrawer, summary, last_counted_total: null }))
  shown.recorder = null
  shown.fixCount = vi.fn(async () => ({}))
  live.reset()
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

test("a cashier's page has no list of past shifts, no movements, and never asks for them", async () => {
  shown.isAdmin = false
  for (const drawer of [
    { session: openDrawer, summary: null, last_counted_total: null, history: [closedDrawer] },
    { session: null, summary: null, last_counted_total: '80.00', history: [closedDrawer] },
  ]) {
    shown.drawer = drawer
    shown.movementLoads = []
    const html = page()

    expect(html).not.toContain(en.register.movements)
    expect(html).not.toContain(en.register.history)
    await shown.movementLoads[0]()
  }
  expect(shown.askedMovements).not.toHaveBeenCalled()
})

test('the owner has the past shifts and the movements, and the page asks for them', async () => {
  shown.isAdmin = true

  const html = page()
  await shown.movementLoads[0]()

  expect(html).toContain(en.register.movements)
  expect(html).toContain(en.register.history)
  expect(shown.askedMovements).toHaveBeenCalledWith(7)
})

test('a cashier can print the close-out of the shift they closed', () => {
  shown.drawer = { session: null, summary: null, last_counted_total: '80.00', history: [closedDrawer] }

  page()
  shown.presses.find((press) => press.label === en.register.printClose)!.onClick!()

  expect(shown.printed).toEqual([{ kind: 'closeout', id: 6 }])
})

test('the last shift says its difference in words', () => {
  shown.drawer = { session: null, summary: null, last_counted_total: '77.00', history: [{ ...closedDrawer, closing_count: '77.00', difference: '-3.00' }] }

  const html = page()

  expect(html).toContain(en.register.lastSession)
  expect(html).toContain(`>${en.register.shortage}</div>`)
})

// The words of the line under the count box, tags taken off.
const countLine = () => line().text.replace(/<[^>]*>/g, '')
const countBox = () => elements(tree).find((element) => element.props.inputMode === 'decimal')!
const count = (value: string) =>
  (countBox().props.onChange as (event: { target: { value: string } }) => void)({ target: { value } })

test('the owner sees the difference from the expected cash while counting, asked for when the window opens', async () => {
  shown.isAdmin = true
  // The page holds an older figure than the one Rust gives now.
  shown.getCurrent = vi.fn(async () => ({ session: openDrawer, summary: { ...summary, expected: '200.00' }, last_counted_total: null }))
  openPage()
  click(en.register.closeRegister)
  await settle()
  expect(shown.getCurrent).toHaveBeenCalledWith({ blind: false })
  expect(countLine()).toBe(en.register.countedHint)

  count('190')
  expect(countLine()).toBe(`${en.register.closeShort} 10.00 USD`)
  expect(html).toContain('text-error')
  count('205')
  expect(countLine()).toBe(`${en.register.closeOver} 5.00 USD`)
  count('200')
  expect(countLine()).toBe(en.register.closeSame)
})

test('a cashier counting sees no difference and no sign of one, and nothing is asked', async () => {
  openPage()
  click(en.register.closeRegister)
  await settle()

  for (const typed of ['1', '123.45', '999']) {
    count(typed)
    expect(countLine()).toBe('')
  }
  expect(html).not.toContain('123.45 USD')
  expect(html).not.toContain(en.register.expected)
  expect(shown.getCurrent).not.toHaveBeenCalled()
})

test('after closing, the window says whether the count was short, over or matched', async () => {
  openPage()
  click(en.register.closeRegister)
  count('120')
  click(en.register.confirmClose)
  await settle()

  expect(shown.close).toHaveBeenCalledWith(7, '120.00', undefined)
  expect(html).toContain(en.register.closeSuccess)
  expect(html.replace(/<[^>]*>/g, '')).toContain(`${en.register.difference}: -3.45 USD (${en.register.shortage})`)
})

test('a cashier is told that their cash was added, since no list shows it to them', async () => {
  recorder()
  openPage()
  click(en.register.cashIn)
  type(0, '10')
  type(1, 'Change')

  submit()
  await settle()

  expect(shown.notified).toEqual([en.register.cashInDone])
})

test('the movements show the app\'s own reasons in the language of the screen', () => {
  shown.isAdmin = true
  shown.movements = [customerPayment, { ...bags, reason: 'Debt collection: Bags' }]

  const html = page(arabic)

  expect(html).toContain('تحصيل دين: Ali')
  expect(html).not.toContain('Debt collection: Ali')
  expect(html).toContain('Debt collection: Bags')
})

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

const customerPayment = {
  ...bags,
  id: 32,
  kind: 'debt_payment',
  amount: '25.00',
  reason: 'Debt collection: Ali',
  debt_payment: 4,
}

test('a debt payment movement is labelled as a customer payment, not a debt', () => {
  shown.isAdmin = true
  shown.movements = [customerPayment]

  const englishHtml = page(english)
  const arabicHtml = page(arabic)

  expect(englishHtml).toContain(en.payments.kindDebtPayment)
  expect(englishHtml).not.toContain(`>${en.status.debt}<`)
  expect(arabicHtml).toContain(ar.payments.kindDebtPayment)
  expect(arabicHtml).not.toContain(`>${ar.status.debt}<`)
})

// The page drawn so that its state stays: `tree` holds the handlers, `html` what a person reads.
let tree: ReactElement
let html = ''
function openPage(language: LanguageContextValue = english) {
  function Probe() {
    live.begin()
    tree = RegisterPage({ openPrinterSettings: () => {} }) as ReactElement
    return tree
  }
  const draw = () => {
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <Probe />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
}

type Element = ReactElement<Record<string, unknown>>

// Every element the page asked for, window buttons (`actions`) included.
function elements(node: unknown): Element[] {
  if (Array.isArray(node)) return node.flatMap(elements)
  if (typeof node !== 'object' || node === null || !('props' in node)) return []
  const element = node as Element
  return [element, ...elements(element.props.actions), ...elements(element.props.children)]
}

const button = (label: string) => elements(tree).find((element) => element.props.children === label)!
const click = (label: string) => (button(label).props.onClick as () => void)()
const form = () => elements(tree).find((element) => element.type === 'form')!
const inputs = () => elements(form()).filter((element) => element.type === 'input')
const type = (field: number, value: string) =>
  (inputs()[field].props.onChange as (event: { target: { value: string } }) => void)({ target: { value } })
const submitHandler = () => form().props.onSubmit as (event: { preventDefault: () => void }) => void
const submit = () => submitHandler()({ preventDefault: () => {} })
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

// The line above the buttons: its text and how it is coloured.
function line(): { text: string; className: string } {
  const match = html.match(/<p[^>]*aria-live="polite"[^>]*>(.*?)<\/p>/)
  expect(match).not.toBeNull()
  const span = match![1].match(/^<span class="([^"]*)">(.*)<\/span>$/)
  return span ? { className: span[1], text: span[2] } : { className: '', text: match![1] }
}

function recorder(run: () => Promise<unknown> = async () => ({})) {
  const spy = vi.fn(run)
  shown.recorder = { run: spy, lookup: vi.fn() }
  return spy
}

test('a cash in window says what is missing, and only a wrong amount is red', () => {
  recorder()
  openPage()
  click(en.register.cashIn)
  const confirm = () => button(en.common.confirm)

  expect(line()).toEqual({ text: en.register.missingAmount, className: 'opacity-70' })
  expect(confirm().props.disabled).toBe(true)
  expect(html).not.toContain('input-error')

  for (const wrong of ['abc', '0']) {
    type(0, wrong)
    expect(line()).toEqual({ text: en.debts.invalidAmount, className: 'text-error' })
    expect(inputs()[0].props.className).toContain('input-error')
    expect(confirm().props.disabled).toBe(true)
  }

  type(0, '10')
  expect(line()).toEqual({ text: en.register.missingReason, className: 'opacity-70' })
  expect(html).not.toContain('input-error')
  expect(html).not.toContain('text-error">')

  type(1, 'Change')
  expect(line().text).toBe('')
  expect(confirm().props.disabled).toBe(false)
})

test('the cash out window reads in Arabic', () => {
  shown.isAdmin = true
  recorder()
  openPage(arabic)
  click(ar.register.cashOut)

  expect(line().text).toBe(ar.register.missingAmount)
  type(0, '10')
  expect(line().text).toBe(ar.register.missingReason)
})

test('Enter in the cash window presses Confirm, and Cancel stays a plain button', () => {
  recorder()
  openPage()
  click(en.register.cashIn)

  expect(form().props.noValidate).toBe(true)
  expect(inputs()).toHaveLength(2)
  expect(button(en.common.confirm).props.type).toBe('submit')
  expect(button(en.common.confirm).props.form).toBe(form().props.id)
  expect(button(en.common.confirm).props.onClick).toBeUndefined()
  expect(button(en.common.cancel).props.type).toBe('button')
})

test('submitting while something is missing saves nothing', async () => {
  const run = recorder()
  openPage()
  click(en.register.cashIn)

  submit()
  type(0, '10')
  submit()
  await settle()

  expect(run).not.toHaveBeenCalled()
})

test('two presses before the page redraws save one movement', async () => {
  const run = recorder()
  openPage()
  click(en.register.cashIn)
  type(0, '10')
  type(1, ' Change ')

  const press = submitHandler()
  press({ preventDefault: () => {} })
  press({ preventDefault: () => {} })
  await settle()

  expect(run).toHaveBeenCalledTimes(1)
  expect(run).toHaveBeenCalledWith('cash_movement_create', {
    client_reference: expect.any(String), session: 7, kind: 'cash_in', amount: '10.00', reason: 'Change',
  })
})

test('a refused movement can be sent again', async () => {
  const run = recorder(async () => { throw new Error('refused') })
  openPage()
  click(en.register.cashIn)
  type(0, '10')
  type(1, 'Change')

  submit()
  await settle()
  submit()
  await settle()

  expect(run).toHaveBeenCalledTimes(2)
})

test('the count correction window asks for the reason once the amount is good', async () => {
  shown.isAdmin = true
  shown.drawer = { session: null, summary: null, last_counted_total: '80.00', history: [closedDrawer] }
  openPage()
  click(en.register.fixCount)

  expect(line().text).toBe('')
  type(0, 'abc')
  expect(line().text).toBe('')
  // A drawer can be counted as empty.
  type(0, '0')
  expect(line()).toEqual({ text: en.register.missingReason, className: 'opacity-70' })
  submit()
  expect(shown.fixCount).not.toHaveBeenCalled()

  type(1, 'Miscounted')
  expect(line().text).toBe('')
  expect(button(en.common.save).props.type).toBe('submit')
  expect(button(en.common.save).props.form).toBe(form().props.id)
  expect(button(en.common.save).props.onClick).toBeUndefined()
  expect(button(en.common.cancel).props.type).toBe('button')

  const press = submitHandler()
  press({ preventDefault: () => {} })
  press({ preventDefault: () => {} })
  await settle()

  expect(shown.fixCount).toHaveBeenCalledTimes(1)
  expect(shown.fixCount).toHaveBeenCalledWith(6, '0.00', 'Miscounted')
})

test('closing the drawer stays click-only: Enter has nothing to submit', () => {
  openPage()
  click(en.register.closeRegister)

  expect(button(en.register.confirmClose).props.type).not.toBe('submit')
  expect(elements(tree).some((element) => element.type === 'form' || element.props.type === 'submit')).toBe(false)
})
