import { renderToStaticMarkup } from 'react-dom/server'
import type { ReactElement } from 'react'
import { expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import Layout from './Layout'

const shown = vi.hoisted(() => ({ lock: undefined as unknown as () => void, logout: undefined as unknown as () => Promise<void> }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ lock: shown.lock, logout: shown.logout }) }))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('./useBanner', () => ({ useBanner: () => ({ clear: () => {} }) }))
vi.mock('./useBackupStatus', () => ({ useBackupStatus: () => ({ status: null }) }))
vi.mock('./Banner', () => ({ BannerStack: () => null }))
vi.mock('./BackupReminder', () => ({ default: () => null }))
vi.mock('./PendingBanner', () => ({ default: () => null }))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

for (const language of [english, { ...english, lang: 'ar' as const, t: ar, dir: 'rtl' as const }]) {
  test(`Lock now sits beside Sign out and only locks (${language.lang})`, () => {
    live.reset()
    shown.lock = vi.fn()
    shown.logout = vi.fn(async () => {})
    let tree: ReactElement | undefined
    function Probe() {
      live.begin()
      tree = Layout({ activePage: 'sales', onNavigate: () => {}, shopName: 'Shop', username: 'sara', role: 'user', children: null }) as ReactElement
      return tree
    }
    const html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <Probe />
      </LanguageContext.Provider>,
    )

    expect(html.indexOf(language.t.shell.lockNow)).toBeGreaterThan(-1)
    expect(html.indexOf(language.t.shell.lockNow)).toBeLessThan(html.indexOf(language.t.auth.logout))
    const button = findElement(tree, (element) => element.type === 'button' && element.props?.title === language.t.shell.lockNow)!
    ;(button.props!.onClick as () => void)()

    expect(shown.lock).toHaveBeenCalledTimes(1)
    expect(shown.logout).not.toHaveBeenCalled()
  })
}
