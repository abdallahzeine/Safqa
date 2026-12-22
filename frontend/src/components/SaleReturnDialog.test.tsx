import type { ReactElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import { SaleReturnDialog } from './SaleReturnDialog'

// The dialog is driven through its own handlers: React's state hooks are replaced by ones that keep
// their values between two draws (see test/liveRender.ts).
vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})

const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'SYP', setLanguage: () => {}, toggleLanguage: () => {},
}
const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

const sale = parseCommandOutput('sale_create', {
  sale: {
    id: 1,
    order_number: 1,
    occurred_at: '2026-11-22T10:15:00.000000Z',
    total: '50.00',
    status: 'paid',
    method: 'cash',
    amount_paid: '50.00',
    remaining: '0.00',
    created_by: 1,
    created_by_username: 'owner',
    is_cancelled: false,
    on_credit: false,
    client_reference: null,
    notes: '',
    items: [
      { id: 10, sale: 1, product: 1, variant: 10, product_name: 'Coffee', variant_name: 'Large', quantity: 5, unit_price: '10.00', line_total: '50.00' },
    ],
    payments: [
      { id: 1, sale: 1, amount: '50.00', method: 'cash', occurred_at: '2026-11-22T10:15:00.000000Z', recorded_by: 1, cash_attached: null },
    ],
    returns: [],
  },
  duplicate: false,
  cash_attached: null,
}).sale

test('Arabic return dialog uses a numeric text input for return quantity', () => {
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={arabic}>
      <SaleReturnDialog
        sale={sale}
        cancel={false}
        busy={false}
        error={null}
        onClose={() => {}}
        onSubmit={() => {}}
      />
    </LanguageContext.Provider>,
  )
  const qtyInput = html.match(/<input\b[^>]*aria-label="[^"]*Coffee \(Large\)"[^>]*>/)
  expect(qtyInput).not.toBeNull()
  expect(qtyInput![0]).toContain('type="text"')
  expect(qtyInput![0]).toContain('inputMode="numeric"')
})

// The same sale, paid 20 in cash and 30 by card, so a return of two items leaves the cash to choose.
const splitSale = parseCommandOutput('sale_create', {
  sale: {
    ...sale,
    payments: [
      { ...sale.payments[0], id: 1, amount: '20.00', method: 'cash' },
      { ...sale.payments[0], id: 2, amount: '30.00', method: 'card' },
    ],
  },
  duplicate: false,
  cash_attached: null,
}).sale

let tree: ReactElement
let html = ''
function open({ cancel = false, language = english } = {}) {
  const onSubmit = vi.fn()
  function Probe() {
    live.begin()
    tree = SaleReturnDialog({
      sale: splitSale, cancel, busy: false, error: null, onClose: () => {}, onSubmit,
    }) as ReactElement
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
  return onSubmit
}

beforeEach(() => {
  live.reset()
  html = ''
})

type Change = (event: { target: { value: string } }) => void

function type(label: string, value: string) {
  const input = findElement(tree, (element) => element.type === 'input' && String(element.props?.['aria-label']).startsWith(label))!
  ;(input.props!.onChange as Change)({ target: { value } })
}

// The dialog's Confirm button, which sits in the modal's `actions`.
function confirm() {
  const actions = (tree.props as { actions: unknown }).actions
  return findElement(actions, (element) =>
    element.props?.children === en.common.confirm || element.props?.children === ar.common.confirm)!
}
const press = () => (confirm().props!.onClick as () => void)()

// The line above the buttons: its text and how it is coloured.
function line(): { text: string; className: string } {
  const match = html.match(/<p[^>]*aria-live="polite"[^>]*>(.*?)<\/p>/)
  expect(match).not.toBeNull()
  const span = match![1].match(/^<span class="([^"]*)">(.*)<\/span>$/)
  return span ? { className: span[1], text: span[2] } : { className: '', text: match![1] }
}

test('a return says what is missing, one thing at a time, and Confirm follows it', () => {
  const onSubmit = open()

  expect(line()).toEqual({ text: en.returns.missingItems, className: 'opacity-70' })
  expect(confirm().props!.disabled).toBe(true)

  type(en.returns.quantity, '2')
  expect(line()).toEqual({ text: en.returns.missingReason, className: 'opacity-70' })
  expect(confirm().props!.disabled).toBe(true)

  type(en.returns.cash, '25')
  expect(line()).toEqual({ text: en.returns.missingCash, className: 'text-error' })
  expect(confirm().props!.disabled).toBe(true)

  type(en.returns.cash, '5')
  type(en.returns.reason, '   ')
  expect(line()).toEqual({ text: en.returns.missingReason, className: 'opacity-70' })

  type(en.returns.reason, ' Broken ')
  expect(line()).toEqual({ text: '', className: '' })
  expect(confirm().props!.disabled).toBe(false)

  press()
  expect(onSubmit).toHaveBeenCalledWith({ reason: 'Broken', refund_cash: '5.00' }, [{ item_id: 10, quantity: 2 }])
})

test('a cancel asks for its own reason, in both languages', () => {
  open({ cancel: true })
  expect(line()).toEqual({ text: en.returns.missingCancelReason, className: 'opacity-70' })
  expect(confirm().props!.disabled).toBe(true)

  type(en.returns.reason, 'Mistake')
  expect(line().text).toBe('')
  expect(confirm().props!.disabled).toBe(false)

  live.reset()
  open({ cancel: true, language: arabic })
  expect(line().text).toBe(ar.returns.missingCancelReason)
})

test('a return in Arabic reads in Arabic', () => {
  open({ language: arabic })

  expect(line().text).toBe(ar.returns.missingItems)
})

test.each([false, true])('Enter submits nothing here: no form and no submit button (cancel: %s)', (cancel) => {
  open({ cancel })

  // The one form is the modal's backdrop, which closes it and holds none of the fields.
  expect(html.match(/<form\b/g)).toHaveLength(1)
  expect(html).toContain('class="modal-backdrop"')
  expect(html).not.toContain('type="submit"')
})
