import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { savedPayment } from '../test/customerPayments'
import { findElement, live } from '../test/liveRender'
import DebtsPage from './DebtsPage'

// The page is driven the way a cashier does: open a customer, press "Receive payment", submit the form.
// There is no browser here, so React's state hooks are replaced by ones that keep their values between
// two server renders (see test/liveRender.ts), and the parts with state of their own are stubbed. The
// stubs keep what the page gave them (the list, the panel, the payment form) so the test can press them.
const shown = vi.hoisted(() => ({
  autoPrint: false,
  list: null as unknown,
  panel: null as null | { onReceive: () => void; onPrintReceipt: (receipt: unknown) => void; notices: unknown; payment: unknown },
  form: null as null | { onSubmit: (cents: number, method: 'cash' | 'card') => Promise<string | null> },
  run: undefined as unknown as (command: string, input: unknown) => Promise<unknown>,
  lookup: undefined as unknown as () => Promise<unknown>,
  print: undefined as unknown as (input: unknown) => Promise<void>,
  reloadList: undefined as unknown as () => Promise<void>,
  reloadLedger: undefined as unknown as () => Promise<void>,
  accounts: [] as unknown[],
  history: null as unknown,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: false, recorder: { run: (c: string, i: unknown) => shown.run(c, i), lookup: () => shown.lookup() } }),
}))
vi.mock('../components/PendingBanner', () => ({
  usePending: () => ({ ready: true, waiting: [], check: async () => [] }),
}))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: (i: unknown) => shown.print(i), dismissFailure: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { autoPrint: shown.autoPrint, timeZone: 'UTC' } }),
}))
vi.mock('../hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../hooks')>()),
  // The page loads two things: the customers (starts as a list) and the open customer's ledger (starts as null).
  useLoad: (_load: unknown, initial: unknown) => initial === null
    ? { data: shown.history, loading: false, error: null, reload: () => shown.reloadLedger() }
    : { data: shown.accounts, loading: false, error: null, reload: () => shown.reloadList() },
}))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  Async: ({ children }: { children: ReactNode }) => { shown.list = children; return children },
}))
vi.mock('../components/CustomerDebtPanel', () => ({
  default: (props: NonNullable<typeof shown.panel> & { payment: ReactNode; notices: ReactNode }) => {
    shown.panel = props
    return <section>{props.notices}{props.payment}</section>
  },
}))
vi.mock('../components/DebtPaymentForm', () => ({
  default: (props: NonNullable<typeof shown.form>) => { shown.form = props; return <form /> },
}))

const ID = 7
const OWES_FORTY_THEN_SIXTY = {
  customer: ID,
  history: parseCommandOutput('customer_ledger', {
    customer_name: 'Ahmad',
    entries: [
      { kind: 'debt', id: 3, amount: '40.00', occurred_at: '2026-11-22T10:00:00.000000Z', remaining_balance: '40.00', status: 'open', sale_id: null, order_number: null, notes: '', items: [] },
      { kind: 'debt', id: 4, amount: '60.00', occurred_at: '2026-11-23T10:00:00.000000Z', remaining_balance: '60.00', status: 'open', sale_id: 9, order_number: 5, notes: '', items: [] },
    ],
    debt_count: 2, payment_count: 0, return_count: 0,
    total_debts: '100.00', total_paid: '0.00', total_returned: '0.00', total_remaining: '100.00',
  }),
}

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

let html = ''
function open(language: LanguageContextValue) {
  const draw = () => {
    live.begin()
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <DebtsPage openPrinterSettings={() => {}} />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
  // Press the customer in the list, then "Receive payment" in their panel.
  const row = findElement(shown.list, (element) => element.type === 'button')
  ;(row!.props!.onClick as () => void)()
  shown.panel!.onReceive()
  expect(shown.form).not.toBeNull()
}

beforeEach(() => {
  live.reset()
  shown.autoPrint = false
  shown.list = null
  shown.panel = null
  shown.form = null
  shown.run = vi.fn(async () => savedPayment())
  shown.lookup = vi.fn(async () => ({ state: 'absent' }))
  shown.print = vi.fn(async () => {})
  shown.reloadList = vi.fn(async () => {})
  shown.reloadLedger = vi.fn(async () => {})
  shown.accounts = parseCommandOutput('customers_list', [
    { id: ID, name: 'Ahmad', phone: null, note: null, credit_limit: null, balance: '100.00' },
  ])
  shown.history = OWES_FORTY_THEN_SIXTY
  html = ''
})

const runCalls = () => vi.mocked(shown.run).mock.calls

test('one payment that covers two debts is one customer_payment_create call, not one call per debt', async () => {
  open(english)
  const fieldError = await shown.form!.onSubmit(8000, 'cash')

  expect(fieldError).toBeNull()
  expect(runCalls()).toHaveLength(1)
  const [command, input] = runCalls()[0]
  expect(command).toBe('customer_payment_create')
  expect(input).toMatchObject({ customer_id: ID, amount: '80.00', method: 'cash' })
  expect(shown.print).not.toHaveBeenCalled()
})

test('after a saved payment the page says so and offers Print receipt, in English', async () => {
  open(english)
  await shown.form!.onSubmit(8000, 'cash')

  expect(html).toContain('alert-success')
  expect(html).toContain(en.debts.paymentSaved.replace('{amount}', '80.00 USD'))
  expect(html).toContain('Print receipt')
  expect(html).not.toContain('alert-warning')
})

test('after a saved payment the page offers Print receipt in Arabic too', async () => {
  open(arabic)
  await shown.form!.onSubmit(8000, 'cash')

  expect(html).toContain('alert-success')
  expect(html).toContain('طباعة الإيصال')
  expect(html).toContain('تم حفظ دفعة بقيمة')
})

test('Print receipt prints the receipt of that very payment', async () => {
  open(english)
  await shown.form!.onSubmit(8000, 'cash')
  const [, input] = runCalls()[0]

  const button = findElement(shown.panel!.notices, (element) => element.props?.children === 'Print receipt')
  expect(button).not.toBeNull()
  ;(button!.props!.onClick as () => void)()

  expect(shown.print).toHaveBeenCalledTimes(1)
  expect(shown.print).toHaveBeenCalledWith({
    kind: 'payment_receipt',
    client_reference: (input as { client_reference: string }).client_reference,
  })
})

test('a payment row of the customer panel prints through the same print path as the banner', async () => {
  open(english)

  shown.panel!.onPrintReceipt({ kind: 'payment_receipt', id: 5 })

  expect(shown.print).toHaveBeenCalledTimes(1)
  expect(shown.print).toHaveBeenCalledWith({ kind: 'payment_receipt', id: 5 })
})

test('with auto-print on, the receipt prints by itself once, like a sale', async () => {
  shown.autoPrint = true
  open(english)
  await shown.form!.onSubmit(8000, 'cash')

  expect(shown.print).toHaveBeenCalledTimes(1)
  expect(shown.print).toHaveBeenCalledWith(expect.objectContaining({ kind: 'payment_receipt' }))
  expect(html).toContain('Print receipt')
})

test('a payment that was already saved is not printed again by itself', async () => {
  shown.autoPrint = true
  shown.run = vi.fn(async () => savedPayment({ duplicate: true }))
  open(english)
  await shown.form!.onSubmit(8000, 'cash')

  expect(shown.print).not.toHaveBeenCalled()
  expect(html).toContain('Print receipt')
})

test('a cash payment taken with no drawer open still shows the receipt and the drawer warning', async () => {
  shown.run = vi.fn(async () => savedPayment({ cash_attached: false }))
  open(english)
  await shown.form!.onSubmit(8000, 'cash')

  expect(html).toContain(en.messages.debtCashMissed)
  expect(html).toContain('Print receipt')
})

test('a payment above the balance shows the field error, saves nothing and shows no receipt', async () => {
  shown.run = vi.fn(async () => {
    throw new DesktopInvokeError({ kind: 'backend', error: { code: 'overpayment', message: 'too much' } })
  })
  open(english)
  const fieldError = await shown.form!.onSubmit(12000, 'cash')

  expect(fieldError).toBe(en.messages.amountExceeds)
  expect(runCalls()).toHaveLength(1)
  expect(html).not.toContain('Print receipt')
  expect(html).not.toContain('alert-success')
})

test('a cash payment with the drawer closed shows its message on the field', async () => {
  shown.run = vi.fn(async () => {
    throw new DesktopInvokeError({ kind: 'backend', error: { code: 'register_required', message: 'open the drawer' } })
  })
  open(english)
  const fieldError = await shown.form!.onSubmit(8000, 'cash')

  expect(fieldError).toBe(en.errors.register_required)
  expect(html).not.toContain('Print receipt')
})

test('when the answer is lost and nothing confirms the payment, no receipt is offered and it is not sent again', async () => {
  shown.run = vi.fn(async () => { throw new DesktopInvokeError({ kind: 'outcome_unknown' }) })
  open(english)
  const fieldError = await shown.form!.onSubmit(8000, 'cash')

  expect(fieldError).toBeNull()
  expect(runCalls()).toHaveLength(1)
  expect(html).not.toContain('Print receipt')
})
