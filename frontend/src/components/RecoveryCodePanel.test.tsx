import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { formatDateTime } from '../utils/dates'
import RecoveryCodePanel from './RecoveryCodePanel'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { timeZone: 'UTC' } }),
}))

type Status = { created_at: string | null; username: string | null; works: boolean }

const state = vi.hoisted(() => ({
  data: { created_at: null, username: null, works: false } as {
    created_at: string | null
    username: string | null
    works: boolean
  },
}))

vi.mock('../hooks', () => ({
  useLoad: () => ({ data: state.data, loading: false, error: null, reload: async () => {} }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

const MADE_AT = '2026-11-29T09:30:00.123456Z'

function render(status: Status, language = english): string {
  state.data = status
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <RecoveryCodePanel />
    </LanguageContext.Provider>,
  )
}

function text(html: string): string {
  return html.replace(/<[^>]*>/g, '')
}

beforeEach(() => {
  state.data = { created_at: null, username: null, works: false }
})

test('a code whose maker is no longer an active owner is shown as not working, with a way to make a new one', () => {
  const html = render({ created_at: MADE_AT, username: 'owner', works: false })
  expect(html).toContain('role="alert"')
  expect(text(html)).toContain(en.recoveryCode.notWorking.replace('{username}', 'owner'))
  // It must not also say the code was made as if it worked.
  expect(text(html)).not.toContain(formatDateTime(MADE_AT, 'UTC'))
  expect(html).toContain(en.recoveryCode.make)
})

test('the warning is written in Arabic too', () => {
  const html = render({ created_at: MADE_AT, username: 'owner', works: false }, arabic)
  expect(text(html)).toContain(ar.recoveryCode.notWorking.replace('{username}', 'owner'))
})

test('a code made by an active owner shows when it was made and no warning', () => {
  const html = render({ created_at: MADE_AT, username: 'owner', works: true })
  expect(html).not.toContain('role="alert"')
  expect(text(html)).not.toContain('will not work')
  expect(text(html)).toContain('A recovery code was made for owner on')
  expect(text(html)).toContain(formatDateTime(MADE_AT, 'UTC'))
})

test('a shop with no code says so and shows no not-working warning', () => {
  const html = render({ created_at: null, username: null, works: false })
  expect(html).not.toContain('role="alert"')
  expect(text(html)).toContain(en.recoveryCode.none)
  expect(text(html)).not.toContain('will not work')
})
