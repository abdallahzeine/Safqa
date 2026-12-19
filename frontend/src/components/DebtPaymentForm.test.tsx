import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import DebtPaymentForm from './DebtPaymentForm'

const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'SYP', setLanguage: () => {}, toggleLanguage: () => {},
}

test('Arabic debt payment input is a text decimal field', () => {
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={arabic}>
      <DebtPaymentForm
        balance="100.00"
        busy={false}
        checking={false}
        canWrite
        onSubmit={async () => null}
        onClose={() => {}}
      />
    </LanguageContext.Provider>,
  )
  const input = html.match(/<input\b[^>]*aria-label="مبلغ الدفعة"[^>]*>/)
  expect(input).not.toBeNull()
  expect(input![0]).toContain('type="text"')
  expect(input![0]).toContain('inputMode="decimal"')
})
