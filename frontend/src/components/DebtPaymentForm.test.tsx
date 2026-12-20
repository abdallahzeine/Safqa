import type { ReactElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import type { LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import { formatCents } from '../utils/format'
import { MAX_CENTS } from '../utils/money'
import DebtPaymentForm from './DebtPaymentForm'

// The form is driven the way a cashier does it: press "Pay all" or type an amount, then press Record
// payment. There is no browser here, so React's state hooks are replaced by ones that keep their values
// between two draws (see test/liveRender.ts) and the form is drawn by calling it, which hands back the
// tree whose handlers the test presses. The page text is the same tree turned into HTML.
const shown = vi.hoisted(() => ({ language: null as unknown as LanguageContextValue }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks, useId: () => 'id' }
})
vi.mock('../i18n/useLanguage', () => ({ useLanguage: () => shown.language }))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

// 12 000 000 000.00 owed over several debts: each debt is under the cap, the total is over it.
const OVER_THE_CAP = '12000000000.00'
const CAP_TEXT = '9999999999.99'

let tree: ReactElement
let html = ''
function open(balance: string, language: LanguageContextValue = english) {
  shown.language = language
  const onSubmit = vi.fn(async () => null)
  const draw = () => {
    live.begin()
    tree = DebtPaymentForm({ balance, busy: false, checking: false, canWrite: true, onSubmit, onClose: () => {} }) as ReactElement
    html = renderToStaticMarkup(tree)
  }
  live.onChange(draw)
  draw()
  return onSubmit
}

beforeEach(() => {
  live.reset()
  html = ''
})

const input = () => findElement(tree, (element) => element.type === 'input' && element.props?.type === 'text')!
const payInFull = () => {
  const button = findElement(tree, (element) => element.props?.children === shown.language.t.actions.payInFull)!
  ;(button.props!.onClick as () => void)()
}
const type = (value: string) => (input().props!.onChange as (event: { target: { value: string } }) => void)({ target: { value } })
const record = () => findElement(tree, (element) => element.props?.type === 'submit')!
const submit = () => (tree.props as { onSubmit: (event: { preventDefault: () => void }) => Promise<void> })
  .onSubmit({ preventDefault: () => {} })
const cap = (language: LanguageContextValue) => formatCents(MAX_CENTS, language.lang, language.currency)

// What a person reads: the markup removed and the spaces squeezed.
const words = (text: string) => text.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ')

test('Arabic debt payment input is a text decimal field', () => {
  open('100.00', arabic)

  const field = html.match(/<input\b[^>]*aria-label="مبلغ الدفعة"[^>]*>/)
  expect(field).not.toBeNull()
  expect(field![0]).toContain('type="text"')
  expect(field![0]).toContain('inputMode="decimal"')
})

test('a balance above the cap: Pay all fills the largest amount one payment can be and says the rest needs another', async () => {
  const onSubmit = open(OVER_THE_CAP)

  payInFull()

  expect(input().props!.value).toBe(CAP_TEXT)
  expect(words(html)).toContain(`One payment can be at most ${cap(english)}. The rest needs another payment.`)
  expect(html).not.toContain('text-error')
  expect(record().props!.disabled).toBe(false)

  await submit()

  expect(onSubmit).toHaveBeenCalledTimes(1)
  expect(onSubmit).toHaveBeenCalledWith(MAX_CENTS, 'cash')
})

test('the same note reads in Arabic', () => {
  open(OVER_THE_CAP, arabic)

  payInFull()

  expect(input().props!.value).toBe(CAP_TEXT)
  expect(words(html)).toContain(`أقصى مبلغ للدفعة الواحدة ${cap(arabic)}. الباقي يحتاج إلى دفعة أخرى.`)
})

test('the note goes away once the cashier types another amount', () => {
  open(OVER_THE_CAP)

  payInFull()
  type('500.00')

  expect(words(html)).not.toContain('One payment can be at most')
})

test('a balance under the cap: Pay all fills the balance, shows no note and sends the balance', async () => {
  const onSubmit = open('250.00')

  expect(words(html)).not.toContain('One payment can be at most')
  payInFull()

  expect(input().props!.value).toBe('250.00')
  expect(words(html)).not.toContain('One payment can be at most')
  expect(html).not.toContain('text-error')

  await submit()

  expect(onSubmit).toHaveBeenCalledWith(25000, 'cash')
})

test('a balance of exactly the cap: Pay all fills it with no note and the payment goes through', async () => {
  const onSubmit = open(CAP_TEXT)

  payInFull()

  expect(input().props!.value).toBe(CAP_TEXT)
  expect(words(html)).not.toContain('One payment can be at most')

  await submit()

  expect(onSubmit).toHaveBeenCalledWith(MAX_CENTS, 'cash')
})

test('typing exactly the cap on a bigger balance goes through', async () => {
  const onSubmit = open(OVER_THE_CAP)

  type(CAP_TEXT)

  expect(html).not.toContain('text-error')
  await submit()

  expect(onSubmit).toHaveBeenCalledWith(MAX_CENTS, 'cash')
})

test('typing more than one payment can be, within the balance, is caught in the form and sends nothing', async () => {
  const onSubmit = open(OVER_THE_CAP)

  type('10000000000.00')

  expect(html).toContain('text-error')
  expect(words(html)).toContain(`One payment can be at most ${cap(english)}`)
  expect(words(html)).not.toContain('The rest needs another payment')
  expect(words(html)).not.toContain(en.messages.amountExceeds)
  expect(record().props!.disabled).toBe(true)

  await submit()

  expect(onSubmit).not.toHaveBeenCalled()
})

test('the cap message reads in Arabic', () => {
  open(OVER_THE_CAP, arabic)

  type('10000000000.00')

  expect(html).toContain('text-error')
  expect(words(html)).toContain(`أقصى مبلغ للدفعة الواحدة ${cap(arabic)}`)
  expect(words(html)).not.toContain('الباقي يحتاج إلى دفعة أخرى')
})

test('one cent over the cap is caught, and clearing it back to the cap lets the payment through', async () => {
  const onSubmit = open(OVER_THE_CAP)

  type('10000000000.00')
  expect(record().props!.disabled).toBe(true)
  type(CAP_TEXT)
  expect(record().props!.disabled).toBe(false)
  await submit()

  expect(onSubmit).toHaveBeenCalledWith(MAX_CENTS, 'cash')
})

test('typing more than the balance still says the amount exceeds what is left, even above the cap', async () => {
  const onSubmit = open(OVER_THE_CAP)

  type('12000000000.01')

  expect(words(html)).toContain(en.messages.amountExceeds)
  expect(words(html)).not.toContain('One payment can be at most')
  expect(record().props!.disabled).toBe(true)

  await submit()

  expect(onSubmit).not.toHaveBeenCalled()
})

test('typing more than a small balance still says the amount exceeds what is left', async () => {
  const onSubmit = open('250.00')

  type('250.01')

  expect(words(html)).toContain(en.messages.amountExceeds)
  expect(record().props!.disabled).toBe(true)

  await submit()

  expect(onSubmit).not.toHaveBeenCalled()
})
