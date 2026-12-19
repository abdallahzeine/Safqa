import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, expect, test, vi } from 'vitest'
import { parseCommandOutput, type CustomerLedger } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import CustomerDebtPanel from './CustomerDebtPanel'

// The panel picks its layout from a media query, which a server render cannot subscribe to, so the
// store hook just reads the current value. `window.matchMedia` below says the screen is wide.
vi.mock('react', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react')>()),
  useSyncExternalStore: (_subscribe: unknown, getSnapshot: () => unknown) => getSnapshot(),
}))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('./useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))

afterEach(() => vi.unstubAllGlobals())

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

function panel(history: CustomerLedger, language = english): string {
  vi.stubGlobal('window', { matchMedia: () => ({ matches: true, addEventListener() {}, removeEventListener() {} }) })
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <CustomerDebtPanel
        customer="Ali" history={history} loading={false} error={null} busy={false} canWrite
        onClose={() => {}} onReload={() => {}} onReceive={() => {}} statement={null} editing={false} notices={null} payment={null}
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
