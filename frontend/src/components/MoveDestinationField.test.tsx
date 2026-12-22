import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import MoveDestinationField from './MoveDestinationField'

vi.mock('../hooks', () => ({
  useDebounced: (value: unknown) => value,
  useLoad: () => ({
    data: { rows: [{ id: 3, customer_name: 'Ahmad', customer_phone: null, remaining_balance: '5000.00', status: 'open' }], next_offset: null },
    loading: false, error: null, reload: async () => {},
  }),
}))

const arabic: LanguageContextValue = {
  lang: 'ar', t: ar, dir: 'rtl', currency: 'SYP', setLanguage: () => {}, toggleLanguage: () => {},
}

// Without its own isolate the amount would join a Latin name before it and lose its currency.
test('a destination debt keeps the amount apart from the customer name', () => {
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={arabic}>
      <MoveDestinationField leaving={1} target="" disabled={false} onTarget={() => {}} />
    </LanguageContext.Provider>,
  )

  expect(html).toContain('#3 · ⁨Ahmad⁩ · ⁨5,000 ل.س⁩')
})
