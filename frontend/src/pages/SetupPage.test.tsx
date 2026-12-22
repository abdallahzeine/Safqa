import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { apiErrorSchema } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import SetupPage from './SetupPage'

// The first day: start a new shop, fill the form and press "Create the shop". There is no browser here, so
// React's state hooks keep their values between two server renders (see test/liveRender.ts), and the card
// the screen sits in is stubbed to keep what was put in it.
const shown = vi.hoisted(() => ({
  card: null as unknown,
  banner: null as string | null,
  create: undefined as unknown as (input: unknown) => Promise<unknown>,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ refreshStatus: async () => {} }) }))
vi.mock('../components/useBanner', () => ({
  useBanner: () => ({ showError: (message: string) => { shown.banner = message }, clearError: () => { shown.banner = null } }),
}))
vi.mock('../components/BootCard', () => ({
  default: ({ children }: { children: ReactNode }) => { shown.card = children; return <div>{children}</div> },
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return { ...original, api: { ...original.api, setupCreate: (input: unknown) => shown.create(input) } }
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

let html = ''
function newShop(language: LanguageContextValue) {
  const draw = () => {
    live.begin()
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <SetupPage />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
  const start = findElement(shown.card, (element) =>
    element.type === 'button' && findElement(element, (inner) => inner.props?.children === language.t.setup.newShop) !== null)
  ;(start!.props!.onClick as () => void)()
}

/** The box under a label: the input and whatever stands under it. */
function box(label: string): string {
  const match = html.split('<fieldset').find((part) => part.includes(`>${label}</legend>`))
  expect(match, label).toBeDefined()
  return match!.slice(0, match!.indexOf('</fieldset>'))
}

function fill(label: string, value: string) {
  const field = findElement(shown.card, (element) => element.props?.label === label)
  const input = findElement(field, (element) => element.type === 'input')
  ;(input!.props!.onChange as (event: unknown) => void)({ target: { value } })
}

function create(language: LanguageContextValue) {
  const { t } = language
  fill(t.forms.shopName, 'Corner')
  fill(t.setup.ownerUsername, 'Abu Ali!')
  fill(t.auth.password, 'password1')
  fill(t.auth.confirmPassword, 'password1')
  const form = findElement(shown.card, (element) => element.type === 'form')
  ;(form!.props!.onSubmit as (event: unknown) => void)({ preventDefault: () => {} })
}

function refuse(fields: Record<string, string[]>) {
  shown.create = vi.fn(async () => {
    throw new DesktopInvokeError({
      kind: 'backend',
      error: apiErrorSchema.parse({ code: 'validation', message: 'Refused.', fields }),
    })
  })
}

beforeEach(() => {
  live.reset()
  shown.card = null
  shown.banner = null
  shown.create = vi.fn(async () => ({ recovery_code: 'AAAA' }))
})

test('a name the core refuses is marked at its box with the reason, not only at the top', async () => {
  refuse({ username: ['Use 1 to 150 letters.'] })
  newShop(english)
  create(english)

  await vi.waitFor(() => expect(box('Owner username')).toContain('input-error'))
  expect(box('Owner username')).toContain('Use letters, numbers, spaces and @ . + - _ only, up to 150 characters.')
  expect(box('Shop name')).not.toContain('input-error')
  expect(shown.banner).toBeNull()
})

test('the reason reads in Arabic too', async () => {
  refuse({ username: ['Use 1 to 150 letters.'] })
  newShop(arabic)
  create(arabic)

  await vi.waitFor(() => expect(box('اسم المالك')).toContain('input-error'))
  expect(box('اسم المالك')).toContain('استخدم الحروف والأرقام والمسافات و @ . + - _ فقط، حتى 150 حرفاً.')
})

test('a refused shop name is marked at the shop name box', async () => {
  refuse({ shop_name: ['Shop name must contain 1 to 255 characters.'] })
  newShop(english)
  create(english)

  await vi.waitFor(() => expect(box('Shop name')).toContain('input-error'))
  expect(box('Shop name')).toContain(en.setup.errors.shop_name_long)
  expect(shown.banner).toBeNull()
})

test('a refusal that names no box of the form keeps the banner', async () => {
  refuse({ input: ['Discard the prepared import first.'] })
  newShop(english)
  create(english)

  await vi.waitFor(() => expect(shown.banner).toBe(en.errors.validation))
  expect(html).not.toContain('input-error')
})

test('the password rule stands under the password box from the start, and a mistake takes its place', () => {
  newShop(english)
  expect(box('Password')).toContain('The password needs at least 8 characters.')

  fill('Password', 'short')
  const form = findElement(shown.card, (element) => element.type === 'form')
  ;(form!.props!.onSubmit as (event: unknown) => void)({ preventDefault: () => {} })

  expect(box('Password')).toContain(en.setup.errors.too_short)
  expect(box('Password')).not.toContain('The password needs at least 8 characters.')
})
