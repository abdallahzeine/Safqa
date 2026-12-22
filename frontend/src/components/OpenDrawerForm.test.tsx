import { renderToStaticMarkup } from 'react-dom/server'
import type { ReactElement, ReactNode } from 'react'
import { beforeEach, expect, test, vi } from 'vitest'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import { formatMoney } from '../utils/format'
import OpenDrawerForm from './OpenDrawerForm'

const shown = vi.hoisted(() => ({ run: undefined as unknown as (...input: unknown[]) => Promise<unknown> }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ recorder: { run: shown.run, lookup: vi.fn() } }) }))
vi.mock('./useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

let tree: ReactElement
let html = ''
function show(lastCounted: string | null, language: LanguageContextValue = english) {
  function Probe() {
    live.begin()
    tree = OpenDrawerForm({ lastCounted, onChanged: () => {} }) as ReactElement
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
  shown.run = vi.fn(async () => ({}))
})

const amountBox = () => findElement(tree, (element) => element.props?.inputMode === 'decimal')!
const type = (value: string) =>
  (amountBox().props!.onChange as (event: unknown) => void)({ target: { value } })
const openButton = () => findElement(tree, (element) => element.props?.type === 'submit')!
const submit = async () => {
  const form = findElement(tree, (element) => element.type === 'form')!
  ;(form.props!.onSubmit as (event: unknown) => void)({ preventDefault: () => {} })
  await new Promise((resolve) => setTimeout(resolve, 0))
}
// The text of the line that says what is missing or how the count compares, tags taken off.
const line = () => html.match(/<p[^>]*aria-live="polite"[^>]*>(.*?)<\/p>/)![1]
const words = () => line().replace(/<[^>]*>/g, '')
const money = (wire: string, language = english) => formatMoney(wire, language.lang, 'USD')
const reference = (): ReactNode => html.match(/<p class="text-sm">.*?<\/p>/)?.[0]

test('the amount box starts empty and Open cannot be pressed', async () => {
  show('133000.00')

  expect(amountBox().props!.value).toBe('')
  expect(openButton().props!.disabled).toBe(true)
  expect(words()).toBe(en.register.openingMissing)
  await submit()
  expect(shown.run).not.toHaveBeenCalled()
})

test('the last closing count is shown as a reference, with no button to fill it in', () => {
  show('133000.00')

  expect(reference()).toContain(en.register.lastCounted)
  expect(reference()).toContain(money('133000.00'))
  expect(html.match(/<button/g)).toHaveLength(1)
})

test('a typed amount says how it differs from the last count', () => {
  show('133000.00')

  type('130000')
  expect(words()).toBe(`${en.register.openingShort} ${money('3000.00')}`)
  expect(line()).toContain('text-error')
  expect(openButton().props!.disabled).toBe(false)

  type('134000')
  expect(words()).toBe(`${en.register.openingOver} ${money('1000.00')}`)
  expect(line()).toContain('text-success')

  type('133000')
  expect(words()).toBe(en.register.openingSame)

  type('abc')
  expect(words()).toBe(en.register.invalidAmount)
  expect(openButton().props!.disabled).toBe(true)
})

test('with no earlier drawer there is no reference and no difference, and 0 can be opened', async () => {
  show(null)
  expect(reference()).toBeUndefined()

  type('0')

  expect(words()).toBe('')
  expect(openButton().props!.disabled).toBe(false)
  await submit()
  expect(shown.run).toHaveBeenCalledWith('register_open', { client_reference: expect.any(String), opening_float: '0.00' })
})

test('in Arabic the reference and the shortage read in Arabic', () => {
  show('133000.00', arabic)
  type('130000')

  expect(reference()).toContain(ar.register.lastCounted)
  expect(words()).toBe(`${ar.register.openingShort} ${money('3000.00', arabic)}`)
})
