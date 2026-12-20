import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test } from 'vitest'
import { errorMessage } from '../api/client'
import { apiErrorSchema, parseCommandOutput } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { formatMoney } from '../utils/format'
import DebtEditor, { type DebtEditAction } from './DebtEditor'

// What Rust sends when a manual debt, or an edit that raises or moves a debt, would take a customer
// past their credit limit: the limit and the balance, as plain amounts.
const refusal = new DesktopInvokeError({
  kind: 'backend',
  error: apiErrorSchema.parse({
    code: 'credit_limit',
    message: 'This debt would exceed the customer credit limit.',
    details: { limit: '500.00', balance: '450.00' },
  }),
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

const ledger = parseCommandOutput('customer_ledger', {
  customer_name: 'Hala',
  entries: [{
    kind: 'debt', id: 4, amount: '450.00', occurred_at: '2026-11-22T10:15:00.000000Z', remaining_balance: '450.00',
    status: 'open', sale_id: null, order_number: null, notes: '', items: [],
  }],
  debt_count: 1, payment_count: 0, return_count: 0,
  total_debts: '450.00', total_paid: '0.00', total_returned: '0.00', total_remaining: '450.00',
})
const [entry] = ledger.entries
if (entry.kind !== 'debt') throw new Error('The sample entry is a debt.')

const add: DebtEditAction = { kind: 'add', customer: 'Hala', customerId: 1 }
const edit: DebtEditAction = { kind: 'edit', customer: 'Hala', customerId: 1, entry }

// The form, after the page turned the refusal into its message the way DebtsPage does.
function form(action: DebtEditAction, language: LanguageContextValue): string {
  const money = (wire: string) => formatMoney(wire, language.lang, language.currency)
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <DebtEditor
        action={action} customers={[]} canWrite busy={false} checking={false}
        error={errorMessage(refusal, language.t, money)} onSubmit={() => {}} onClose={() => {}}
      />
    </LanguageContext.Provider>,
  )
}

// What a person reads: the markup removed and the spaces squeezed.
const words = (html: string) => html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ')

// Two accounts share the name Hala. The debt is on the first one (id 1).
const accounts = parseCommandOutput('customers_list', [
  { id: 1, name: 'Hala', phone: '0911', note: null, credit_limit: null, balance: '450.00' },
  { id: 2, name: 'Hala', phone: '0922', note: null, credit_limit: null, balance: '30.00' },
])

function editForm(language: LanguageContextValue): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <DebtEditor
        action={edit} customers={accounts} canWrite busy={false} checking={false} error={null}
        onSubmit={() => {}} onClose={() => {}}
      />
    </LanguageContext.Provider>,
  )
}

test('editing a debt shows the customer picker with the debt\'s own account selected, in both languages', () => {
  for (const language of [english, arabic]) {
    const html = editForm(language)
    expect(html).toContain('type="search"')
    expect(html).toContain('value="Hala"')
    expect(words(html)).toContain(`Hala · 0911 · ${formatMoney('450.00', language.lang, language.currency)}`)
    // The other Hala is not offered until the owner starts a new search.
    expect(words(html)).not.toContain('0922')
  }
})

test('the add-debt form says the customer would go over the credit limit, with the limit and the balance', () => {
  const html = form(add, english)
  expect(html).toContain('role="alert"')
  expect(words(html)).toContain(
    'The customer would go over their credit limit. Limit 500.00 USD, current balance 450.00 USD.',
  )
  expect(words(html)).not.toContain('sale')
})

test('the edit-debt form says the same when a raise or a move is refused', () => {
  const html = form(edit, english)
  expect(html).toContain('role="alert"')
  expect(words(html)).toContain(
    'The customer would go over their credit limit. Limit 500.00 USD, current balance 450.00 USD.',
  )
})

test('both forms say it in Arabic', () => {
  for (const action of [add, edit]) {
    const text = words(form(action, arabic))
    expect(text).toContain('سيتجاوز العميل حد الدين. الحد')
    expect(text).toContain('والرصيد الحالي')
    expect(text).not.toContain('البيعة')
  }
})
