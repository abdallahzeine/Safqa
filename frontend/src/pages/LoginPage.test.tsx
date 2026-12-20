import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { memoryStorage } from '../test/memoryStorage'
import { rememberRestored } from '../utils/restoredNotice'
import LoginPage from './LoginPage'

// After a restore the shop lands on this screen, which says which backup it went back to. The note is
// read from session storage, so the test stores one the way the restore screens do and draws the page.
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ login: async () => ({}), changePassword: async () => {} }) }))
vi.mock('../components/Banner', () => ({ BannerStack: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

const draw = (language: LanguageContextValue) =>
  renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <LoginPage />
    </LanguageContext.Provider>,
  )

// Taken at 11:00 UTC: 15:00 for a shop on Dubai time (UTC+4, no daylight saving).
const BACKUP = '2026-11-27T11:00:00.123456Z'

beforeEach(() => vi.stubGlobal('sessionStorage', memoryStorage()))
afterEach(() => vi.unstubAllGlobals())

test('the Restored to note shows the backup time on the restored shop\'s clock', () => {
  rememberRestored(BACKUP, 'Asia/Dubai')

  expect(draw(english)).toContain('Restored to 27/11/2026 15:00.')
})

test('the note reads the same way in Arabic, with the time kept left to right', () => {
  rememberRestored(BACKUP, 'Asia/Dubai')

  expect(draw(arabic)).toContain('تمت الاستعادة إلى \u206627/11/2026 15:00\u2069.')
})

test('a restore that kept no zone is shown in the default zone, and with no restore there is no note', () => {
  rememberRestored(BACKUP, null)
  expect(draw(english)).toContain('Restored to ')

  // Reading the note cleared it, so the next draw of the screen has none.
  expect(draw(english)).not.toContain('Restored to')
})
