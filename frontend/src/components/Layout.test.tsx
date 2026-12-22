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

// A narrow window has no room for the name: it goes, and what is left may not be squeezed under its neighbours.
test('the header drops the name and the menu word in a narrow window, and the title side never shrinks', () => {
  live.reset()
  live.begin()
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={english}>
      <Layout activePage="history" onNavigate={() => {}} shopName="Shop" username="a-very-long-user-name" role="user">{null}</Layout>
    </LanguageContext.Provider>,
  )

  expect(html).toContain('class="navbar-start w-auto flex-1 gap-3"')
  expect(html).toContain('<span class="flex min-w-0 items-baseline gap-1 text-sm max-sm:hidden">')
  expect(html).toContain(`<span class="max-sm:sr-only">${en.shell.menuTitle}</span>`)
  expect(html).toContain(`<span class="whitespace-nowrap text-lg font-bold">${en.nav.history}</span>`)
})
