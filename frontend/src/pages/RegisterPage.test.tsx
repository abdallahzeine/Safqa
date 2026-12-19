import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import RegisterPage from './RegisterPage'

// The page loads the drawer (it starts as an empty drawer) and the movements (they start as []).
// These tests hand it an open drawer and look at which buttons it draws for a cashier and for the owner.
const shown = vi.hoisted(() => ({ isAdmin: false, drawer: null as unknown }))

vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: shown.isAdmin, recorder: null }),
}))
vi.mock('../components/DocView', () => ({ DocumentPreview: () => null }))
vi.mock('../components/OpenDrawerForm', () => ({ default: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))
vi.mock('../components/useToast', () => ({ useToast: () => ({ notify: () => {} }) }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../hooks', () => ({
  useLoad: (_load: unknown, initial: unknown) => ({
    data: Array.isArray(initial) ? initial : shown.drawer,
    loading: false, error: null, reload: async () => {},
  }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

const openDrawer = {
  id: 7,
  status: 'open',
  opened_at: '2026-11-22T06:00:00.000000Z',
  closed_at: null,
  opening_float: '100.00',
  opening_difference: null,
  closing_count: null,
  expected_total: null,
  difference: null,
  opened_by: 1,
  opened_by_username: 'owner',
  closed_by: null,
  closed_by_username: null,
  opening_note: '',
  closing_note: '',
}

beforeEach(() => {
  shown.drawer = { session: openDrawer, last_counted_total: null, history: [openDrawer] }
})

function page(): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={english}>
      <RegisterPage openPrinterSettings={() => {}} />
    </LanguageContext.Provider>,
  )
}

// The text of every button on the page.
function buttons(html: string): string[] {
  return [...html.matchAll(/<button[^>]*>([^<]*)<\/button>/g)].map(([, text]) => text)
}

test('a cashier sees Cash in and Close but no Cash out on an open drawer', () => {
  shown.isAdmin = false

  const shownButtons = buttons(page())

  expect(shownButtons).toContain(en.register.cashIn)
  expect(shownButtons).toContain(en.register.closeRegister)
  expect(shownButtons).not.toContain(en.register.cashOut)
})

test('the owner sees Cash in, Cash out and Close on an open drawer', () => {
  shown.isAdmin = true

  const shownButtons = buttons(page())

  expect(shownButtons).toContain(en.register.cashIn)
  expect(shownButtons).toContain(en.register.cashOut)
  expect(shownButtons).toContain(en.register.closeRegister)
})
