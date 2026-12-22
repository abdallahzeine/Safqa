import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { apiErrorSchema } from '../api/contracts'
import { findElement, live } from '../test/liveRender'
import LoginPage from './LoginPage'

// The two screens where someone types a new password before the app opens: the forced change and
// "Forgot owner password". The page is called as a function so its own handlers can be pressed.
const shown = vi.hoisted(() => ({ language: null as unknown, change: async () => {} }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../i18n/useLanguage', () => ({ useLanguage: () => shown.language }))
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ login: async () => ({}), changePassword: () => shown.change() }) }))
vi.mock('../components/Banner', () => ({ BannerStack: () => null }))
vi.mock('../components/useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))

const english = { lang: 'en', t: en, dir: 'ltr', currency: 'USD' }
const arabic = { lang: 'ar', t: ar, dir: 'rtl', currency: 'USD' }
const RULE = 'The password needs at least 8 characters.'

type Tree = { props: { onSubmit: (event: unknown) => void; footer: { props: { onClick: () => void } } } }

beforeEach(() => {
  live.reset()
  shown.language = english
  shown.change = async () => {}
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

test('a wrong current password says only that the password is wrong: no user name was typed', async () => {
  shown.change = async () => {
    throw new DesktopInvokeError({
      kind: 'backend',
      error: apiErrorSchema.parse({ code: 'invalid_credentials', message: 'Invalid username or password.' }),
    })
  }
  const type = (autoComplete: string, index: number, value: string) => {
    let seen = 0
    const box = findElement(page(true).tree, (element) => element.props?.autoComplete === autoComplete && seen++ === index)!
    ;(box.props!.onChange as (event: { target: { value: string } }) => void)({ target: { value } })
  }
  type('current-password', 0, 'wrong-one')
  type('new-password', 0, 'evening88')
  type('new-password', 1, 'evening88')

  page(true).tree.props.onSubmit({ preventDefault: () => {} })
  await Promise.resolve()

  const html = page(true).html()
  expect(html).toContain(en.auth.wrongPassword)
  expect(html).not.toContain(en.errors.invalid_credentials)
})
