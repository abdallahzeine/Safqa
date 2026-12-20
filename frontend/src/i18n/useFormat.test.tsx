import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test } from 'vitest'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { apiErrorSchema } from '../api/contracts'
import { ar } from './ar'
import { LanguageContext, type LanguageContextValue } from './context'
import { en } from './en'
import { useFormat } from './useFormat'

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'JOD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

function refusal(error: Record<string, unknown>) {
  return new DesktopInvokeError({ kind: 'backend', error: apiErrorSchema.parse({ message: 'Refused.', ...error }) })
}

function Shown({ show }: { show: (format: ReturnType<typeof useFormat>) => string }) {
  return show(useFormat())
}

function shown(language: LanguageContextValue, show: (format: ReturnType<typeof useFormat>) => string): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <Shown show={show} />
    </LanguageContext.Provider>,
  )
}

test('amounts come out in the language and currency of the shop', () => {
  expect(shown(english, ({ money }) => money('125.50'))).toBe('125.50 JOD')
  expect(shown(english, ({ moneyCents }) => moneyCents(5))).toBe('0.05 JOD')
  expect(shown(arabic, ({ money }) => money('5.07'))).toBe('٥٫٠٧ ر.س')
  expect(shown(arabic, ({ moneyCents }) => moneyCents(123405))).toBe('١٬٢٣٤٫٠٥ ر.س')
})

test('a refusal that names an amount shows it in the shop currency, with nothing passed in by the screen', () => {
  const short = refusal({ code: 'cash_short', details: { short_by: '5.00' } })
  expect(shown(english, ({ formatError }) => formatError(short))).toBe('Not enough cash. 5.00 JOD more is needed.')

  const limit = refusal({ code: 'credit_limit', details: { limit: '100.00', balance: '90.00' } })
  expect(shown(english, ({ formatError }) => formatError(limit)))
    .toBe('The customer would go over their credit limit. Limit 100.00 JOD, current balance 90.00 JOD.')
  expect(shown(arabic, ({ formatError }) => formatError(limit)))
    .toBe('سيتجاوز العميل حد الدين. الحد ١٠٠٫٠٠ ر.س، والرصيد الحالي ٩٠٫٠٠ ر.س.')
})

test('every other failure is worded the way errorMessage words it', () => {
  expect(shown(english, ({ formatError }) => formatError(refusal({ code: 'validation' })))).toBe(en.errors.validation)
  expect(shown(arabic, ({ formatError }) => formatError(new Error('plain')))).toBe(ar.errors.internal)
})
