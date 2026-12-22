import { renderToStaticMarkup } from 'react-dom/server'
import type { ReactElement } from 'react'
import { beforeEach, expect, test, vi } from 'vitest'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import LockScreen from './LockScreen'

const shown = vi.hoisted(() => ({ unlock: undefined as unknown as (password: string) => Promise<void> }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ user: { username: 'sara' }, unlock: (password: string) => shown.unlock(password), logout: async () => {} }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

let tree: ReactElement
let html = ''
function show(language: LanguageContextValue) {
  function Probe() {
    live.begin()
    tree = LockScreen() as ReactElement
    return tree
  }
  const draw = () => {
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <Probe />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
}

beforeEach(() => {
  live.reset()
})

async function unlockWith(error: unknown, language = english): Promise<string> {
  shown.unlock = async () => { throw error }
  show(language)
  const box = findElement(tree, (element) => element.props?.type === 'password')!
  ;(box.props!.onChange as (event: unknown) => void)({ target: { value: 'secret' } })
  const form = findElement(tree, (element) => element.type === 'form')!
  ;(form.props!.onSubmit as (event: unknown) => void)({ preventDefault: () => {} })
  await new Promise((resolve) => setTimeout(resolve, 0))
  return html.match(/<p role="alert"[^>]*>(.*?)<\/p>/)![1]
}

const refusal = (error: ConstructorParameters<typeof DesktopInvokeError>[0]) => new DesktopInvokeError(error)

test('a wrong password on the lock screen says only that the password is wrong', async () => {
  const wrong = refusal({ kind: 'backend', error: { code: 'invalid_credentials', message: 'Invalid username or password.' } })

  expect(await unlockWith(wrong)).toBe(en.auth.wrongPassword)
  live.reset()
  expect(await unlockWith(wrong, arabic)).toBe('كلمة المرور غير صحيحة.')
})

test('the wait after too many tries reads as before', async () => {
  const wait = refusal({
    kind: 'backend',
    error: { code: 'too_many_attempts', message: 'Wait.', details: { retry_after_seconds: 30 } },
  })

  expect(await unlockWith(wait)).toBe(en.errors.too_many_attempts.replace('{seconds}', '30 seconds'))
})
