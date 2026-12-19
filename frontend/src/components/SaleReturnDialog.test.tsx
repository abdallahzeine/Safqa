import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { SaleReturnDialog } from './SaleReturnDialog'

const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'SYP', setLanguage: () => {}, toggleLanguage: () => {},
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
