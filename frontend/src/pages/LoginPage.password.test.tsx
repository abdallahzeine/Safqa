import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { live } from '../test/liveRender'
import LoginPage from './LoginPage'

// The two screens where someone types a new password before the app opens: the forced change and
// "Forgot owner password". The page is called as a function so its own handlers can be pressed.
const shown = vi.hoisted(() => ({ language: null as unknown }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../i18n/useLanguage', () => ({ useLanguage: () => shown.language }))
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ login: async () => ({}), changePassword: async () => {} }) }))
vi.mock('../components/Banner', () => ({ BannerStack: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))

const english = { lang: 'en', t: en, dir: 'ltr', currency: 'USD' }
const arabic = { lang: 'ar', t: ar, dir: 'rtl', currency: 'USD' }
const RULE = 'The password needs at least 8 characters.'

type Tree = { props: { onSubmit: (event: unknown) => void; footer: { props: { onClick: () => void } } } }

beforeEach(() => {
  live.reset()
  shown.language = english
})

function page(forceChange: boolean) {
  live.begin()
  const tree = LoginPage({ forceChange }) as unknown as Tree
  return { tree, html: () => renderToStaticMarkup(tree as unknown as React.ReactElement) }
}

test('the forced change says the rule under the new password until a mistake takes its place', () => {
  const first = page(true)
  const before = first.html()
  expect(before.split(RULE)).toHaveLength(2)

  first.tree.props.onSubmit({ preventDefault: () => {} })
  const after = page(true).html()

  expect(after).toContain(en.auth.passwordTooShort)
  expect(after).not.toContain(RULE)
})

test('the forced change says the rule in Arabic', () => {
  shown.language = arabic
  expect(page(true).html()).toContain('كلمة المرور يجب أن تكون من 8 أحرف على الأقل.')
})

test('the recovery form says the rule under the new password', () => {
  page(false).tree.props.footer.props.onClick()

  const html = page(false).html()

  expect(html).toContain(en.auth.recoverTitle)
  expect(html.split(RULE)).toHaveLength(2)
})
