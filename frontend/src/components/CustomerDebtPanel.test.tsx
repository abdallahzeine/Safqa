import type { ComponentProps } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, expect, test, vi } from 'vitest'
import { parseCommandOutput, type CustomerLedger, type DocumentRequest } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import CustomerDebtPanel from './CustomerDebtPanel'
import type { Button } from './ui'

type ButtonProps = ComponentProps<typeof Button>

// The panel picks its layout from a media query, which a server render cannot subscribe to, so the
// store hook just reads the current value. `window.matchMedia` below says the screen is wide.
vi.mock('react', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react')>()),
  useSyncExternalStore: (_subscribe: unknown, getSnapshot: () => unknown) => getSnapshot(),
}))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('./useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
// Every button the panel draws is kept, so a test can press the one a cashier would.
const drawn = vi.hoisted(() => ({ buttons: [] as ButtonProps[] }))
vi.mock('./ui', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./ui')>()
  return {
    ...actual,
    Button: (props: Parameters<typeof actual.Button>[0]) => {
      drawn.buttons.push(props)
      return actual.Button(props)
    },
  }
})

afterEach(() => {
  vi.unstubAllGlobals()
  drawn.buttons = []
})

const TIME = '2026-11-22T10:15:00.000000Z'
const LATER = '2026-11-22T11:30:00.000000Z'

const debt = {
  kind: 'debt', id: 4, amount: '100.00', occurred_at: TIME, remaining_balance: '60.00', status: 'open',
  sale_id: 41, order_number: 12, notes: '', items: [],
}
const partialReturn = {
  kind: 'return', id: 3, amount: '40.00', occurred_at: LATER, debt_id: 4, sale_id: 41, order_number: 12, is_cancel: false,
}

// A ledger as Rust sends it.
function ledger(entries: unknown[], totals: { returned: string; owed: string }): CustomerLedger {
  return parseCommandOutput('customer_ledger', {
    customer_name: 'Ali', entries,
    debt_count: 1, payment_count: 0, return_count: entries.filter((entry) => (entry as { kind: string }).kind === 'return').length,
    total_debts: '100.00', total_paid: '0.00', total_returned: totals.returned, total_remaining: totals.owed,
  })
}

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

type Printing = { print?: (receipt: DocumentRequest) => void; isPrinting?: (receipt: DocumentRequest) => boolean }

function panel(history: CustomerLedger, language = english, { print = () => {}, isPrinting = () => false }: Printing = {}): string {
  vi.stubGlobal('window', { matchMedia: () => ({ matches: true, addEventListener() {}, removeEventListener() {} }) })
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <CustomerDebtPanel
        customer="Ali" history={history} loading={false} error={null} busy={false} canWrite
        onClose={() => {}} onReload={() => {}} onReceive={() => {}} onPrintReceipt={print} isPrinting={isPrinting}
        statement={null} editing={false} notices={null} payment={null}
      />
    </LanguageContext.Provider>,
  )
}

// What a person reads: the markup removed and the spaces squeezed.
const words = (html: string) => html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ')

test('a return that lowered the debt is a row of the panel, shown as a reduction beside the balance', () => {
  const text = words(panel(ledger([debt, partialReturn], { returned: '40.00', owed: '60.00' })))
  expect(text).toContain('Returns and cancellations')
  expect(text).toContain('Return #12')
  expect(text).toContain('-40.00 USD')
  expect(text).toContain('60.00 USD')
})

test('a whole-sale cancellation reads "Cancelled sale" and a partial return reads "Return"', () => {
  const cancelled = { ...partialReturn, id: 5, amount: '60.00', is_cancel: true }
  const text = words(panel(ledger([{ ...debt, status: 'cancelled', remaining_balance: '0.00' }, partialReturn, cancelled], { returned: '0.00', owed: '0.00' })))
  expect(text).toContain('Return #12 22/11/2026 11:30 -40.00 USD')
  expect(text).toContain('Cancelled sale #12 22/11/2026 11:30 -60.00 USD')
})

test('an Arabic panel names the return in Arabic and keeps its order number left to right', () => {
  const html = panel(ledger([debt, partialReturn], { returned: '40.00', owed: '60.00' }), arabic)
  expect(words(html)).toContain('مرتجع #12')
  expect(html).toContain('<bdi class="font-mono">#12</bdi>')
})

test('an account with no returns has no returns section', () => {
  const text = words(panel(ledger([debt], { returned: '0.00', owed: '100.00' })))
  expect(text).not.toContain('Returns and cancellations')
})

function debtBadge(html: string): { classes: string; text: string } {
  const match = /<span class="([^"]*)">(Settled|Cleared by return|سُوّي بمرتجع)<\/span>/.exec(html)
  return { classes: match?.[1] ?? '', text: match?.[2] ?? '' }
}

test('a debt cleared only by a return shows Cleared by return with a neutral badge, not Settled', () => {
  const clearedDebt = { ...debt, status: 'paid', remaining_balance: '0.00' }
  const fullReturn = { ...partialReturn, amount: '100.00' }
  const html = panel(ledger([clearedDebt, fullReturn], { returned: '100.00', owed: '0.00' }))
  const badge = debtBadge(html)

  expect(badge.text).toBe('Cleared by return')
  expect(badge.classes).toContain('badge-ghost')
  expect(badge.classes).not.toContain('badge-success')
  expect(words(html)).not.toContain('Settled')

  const arabicHtml = panel(ledger([clearedDebt, fullReturn], { returned: '100.00', owed: '0.00' }), arabic)
  expect(debtBadge(arabicHtml).text).toBe('سُوّي بمرتجع')
})

test('a debt cleared by both a payment and a return still shows Settled', () => {
  const clearedDebt = { ...debt, status: 'paid', remaining_balance: '0.00' }
  const payment = { kind: 'payment', id: 7, amount: '40.00', method: 'cash', occurred_at: LATER, debt_id: 4, recorded_by: 1 }
  const restReturn = { ...partialReturn, amount: '60.00' }
  const html = panel(parseCommandOutput('customer_ledger', {
    customer_name: 'Ali', entries: [clearedDebt, payment, restReturn],
    debt_count: 1, payment_count: 1, return_count: 1,
    total_debts: '100.00', total_paid: '40.00', total_returned: '60.00', total_remaining: '0.00',
  }))
  const badge = debtBadge(html)

  expect(badge.text).toBe('Settled')
  expect(badge.classes).toContain('badge-success')
})

test('a debt cleared by a return after a reversed payment shows Cleared by return', () => {
  const clearedDebt = { ...debt, status: 'paid', remaining_balance: '0.00' }
  const reversedPayment = {
    kind: 'payment', id: 7, amount: '40.00', method: 'cash', occurred_at: LATER,
    debt_id: 4, recorded_by: 1, reversed_at: LATER,
  }
  const fullReturn = { ...partialReturn, amount: '100.00' }
  const html = panel(parseCommandOutput('customer_ledger', {
    customer_name: 'Ali', entries: [clearedDebt, reversedPayment, fullReturn],
    debt_count: 1, payment_count: 1, return_count: 1,
    total_debts: '100.00', total_paid: '0.00', total_returned: '100.00', total_remaining: '0.00',
  }))

  expect(debtBadge(html).text).toBe('Cleared by return')
  expect(debtBadge(html).classes).not.toContain('badge-success')
})

test('a payment on another debt does not label a return-cleared debt as Settled', () => {
  const paidByPayment = { ...debt, id: 1, status: 'paid', remaining_balance: '0.00', sale_id: 10, order_number: 1 }
  const payment = { kind: 'payment', id: 7, amount: '100.00', method: 'cash', occurred_at: LATER, debt_id: 1, recorded_by: 1 }
  const clearedByReturn = { ...debt, id: 2, status: 'paid', remaining_balance: '0.00', sale_id: 20, order_number: 2 }
  const fullReturn = { ...partialReturn, debt_id: 2, sale_id: 20, order_number: 2, amount: '100.00' }
  const html = panel(parseCommandOutput('customer_ledger', {
    customer_name: 'Ali', entries: [paidByPayment, payment, clearedByReturn, fullReturn],
    debt_count: 2, payment_count: 1, return_count: 1,
    total_debts: '200.00', total_paid: '100.00', total_returned: '100.00', total_remaining: '0.00',
  }))
  const badges = [...html.matchAll(/<span class="([^"]*)">(Settled|Cleared by return)<\/span>/g)].map((m) => m[2])

  expect(badges).toEqual(['Settled', 'Cleared by return'])
})

// A customer who paid twice: payments 7 and 8, both on debt 4.
const paidTwice = (second: Record<string, unknown> = {}) => parseCommandOutput('customer_ledger', {
  customer_name: 'Ali',
  entries: [
    { ...debt, status: 'paid', remaining_balance: '0.00' },
    { kind: 'payment', id: 7, amount: '40.00', method: 'cash', occurred_at: LATER, debt_id: 4, recorded_by: 1 },
    { kind: 'payment', id: 8, amount: '60.00', method: 'card', occurred_at: LATER, debt_id: 4, recorded_by: 1, ...second },
  ],
  debt_count: 1, payment_count: 2, return_count: 0,
  total_debts: '100.00', total_paid: '100.00', total_returned: '0.00', total_remaining: '0.00',
})

const printButtons = (label: string) => drawn.buttons.filter((button) => button.children === label)
const press = (button: ButtonProps) => button.onClick?.({} as never)

test('every payment in the ledger has a Print receipt button, in English and in Arabic', () => {
  expect(words(panel(paidTwice())).match(/Print receipt/g)).toHaveLength(2)
  expect(printButtons('Print receipt')).toHaveLength(2)

  drawn.buttons = []
  expect(words(panel(paidTwice(), arabic)).match(/طباعة الإيصال/g)).toHaveLength(2)
})

test('pressing Print receipt asks for the receipt of that payment, found by its id', () => {
  const print = vi.fn()
  panel(paidTwice(), english, { print })

  press(printButtons('Print receipt')[1])
  press(printButtons('Print receipt')[0])

  expect(print.mock.calls).toEqual([
    [{ kind: 'payment_receipt', id: 8 }],
    [{ kind: 'payment_receipt', id: 7 }],
  ])
})

test('only the receipt being printed shows as busy', () => {
  const html = panel(paidTwice(), english, { isPrinting: (receipt) => receipt.kind === 'payment_receipt' && receipt.id === 8 })

  expect(html.match(/loading-spinner/g)).toHaveLength(1)
  expect(printButtons('Print receipt').map((button) => button.loading)).toEqual([false, true])
})

test('a reversed payment says so and has no receipt to print', () => {
  const html = panel(paidTwice({ reversed_at: LATER }))

  expect(words(html)).toContain('Reversed')
  expect(words(html).match(/Print receipt/g)).toHaveLength(1)
  expect(printButtons('Print receipt')).toHaveLength(1)
})

const item = { id: 1, product_name: 'Tea', variant_name: 'Box', unit_price: '18.00', quantity: 3, returned_quantity: 0, line_total: '54.00' }
const sold = (changes: Record<string, unknown> = {}, items: unknown[] = [item]) =>
  ({ ...debt, amount: '54.00', remaining_balance: '19.00', items, ...changes })
const account = (entry: unknown) => ledger([entry], { returned: '0.00', owed: '19.00' })

test('a debt leads with what is still owed on it, with the original beside it when they differ', () => {
  expect(words(panel(account(sold())))).toContain('Left 19.00 USD of 54.00 USD')
  expect(words(panel(account(sold()), arabic))).toContain('باقي')
  expect(words(panel(account(sold()), arabic))).toContain('من أصل')

  const untouched = words(panel(account(sold({ remaining_balance: '54.00' }))))
  expect(untouched).toContain('Left 54.00 USD')
  expect(untouched).not.toContain(' of 54.00 USD')
})

test('a settled or cancelled debt reads as nothing owed', () => {
  const settled = sold({ status: 'paid', remaining_balance: '0.00' })
  expect(words(panel(account(settled)))).toContain('Left 0.00 USD of 54.00 USD')
  // The old shop could leave a balance on a debt whose sale was cancelled.
  const cancelled = sold({ status: 'cancelled', remaining_balance: '54.00' })
  expect(words(panel(account(cancelled)))).toContain('Left 0.00 USD of 54.00 USD')
})

test('goods show the quantity, the price of one and the line total', () => {
  const html = panel(account(sold()))
  expect(words(html)).toContain('Tea (Box) 3 × 18.00 USD 54.00 USD')
  expect(words(html)).not.toContain('returned')
  expect(html).not.toContain('line-through')
})

test('goods partly returned say how many came back', () => {
  const html = panel(account(sold({}, [{ ...item, returned_quantity: 1 }])))
  expect(words(html)).toContain('Returned: 1')
  expect(html).not.toContain('line-through')
})

test('goods wholly returned are crossed out and a screen reader hears it', () => {
  const html = panel(account(sold({}, [{ ...item, returned_quantity: 3 }])))
  expect(html).toContain('line-through')
  expect(html).toContain('<span class="sr-only">Fully returned</span>')
})
