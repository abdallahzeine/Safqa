import type { ReactElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { ar } from '../i18n/ar'
import type { LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import CustomerPicker from './CustomerPicker'

// The picker is driven through its own handlers (see test/liveRender.ts).
const shown = vi.hoisted(() => ({ language: null as unknown, create: undefined as unknown as (draft: unknown) => Promise<unknown> }))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../i18n/useLanguage', () => ({ useLanguage: () => shown.language }))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return { ...original, api: { ...original.api, createCustomer: (draft: unknown) => shown.create(draft) } }
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

const accounts = parseCommandOutput('customers_list', [
  { id: 1, name: 'Sara', phone: '0911', note: null, credit_limit: null, balance: '450.00' },
  { id: 2, name: 'Samir', phone: '0922', note: null, credit_limit: null, balance: '30.00' },
])
const [sara] = accounts

let tree: ReactElement
let html = ''
const onSelect = vi.fn()

function open(query = '', selected?: number, language: LanguageContextValue = english) {
  shown.language = language
  const draw = () => {
    live.begin()
    tree = CustomerPicker({ accounts, query, selected, onSearch: () => {}, onSelect }) as ReactElement
    html = renderToStaticMarkup(tree)
  }
  live.onChange(draw)
  draw()
}

beforeEach(() => {
  live.reset()
  onSelect.mockReset()
  shown.create = vi.fn(async () => sara)
  html = ''
})

type Props = Record<string, unknown>
const find = (matches: (props: Props) => boolean) => findElement(tree, element => matches(element.props ?? {}))!.props as Props
const search = () => find(props => props.type === 'search')
const nameBox = () => find(props => props.maxLength === 255)
const phoneBox = () => find(props => props.type === 'tel')
const noteBox = () => find(props => props.maxLength === 4000)
const click = (label: string) =>
  (find(props => props.children === label && typeof props.onClick === 'function').onClick as () => void)()

function enter(box: Props, extra: { repeat?: boolean; isComposing?: boolean } = {}) {
  const event = {
    key: 'Enter',
    repeat: extra.repeat ?? false,
    nativeEvent: { isComposing: extra.isComposing ?? false },
    preventDefault: vi.fn(),
  }
  ;(box.onKeyDown as (e: typeof event) => void)(event)
  return event.preventDefault
}

test('the new-customer form takes the place of the search box and the list, and Cancel brings them back', () => {
  open('Huda')
  expect(html).toContain('type="search"')

  click(en.accounts.new)
  expect(html).not.toContain('type="search"')
  expect(html).not.toContain('<ul')
  expect(nameBox()).toMatchObject({ value: 'Huda', autoFocus: true })
  expect(html).toContain(en.accounts.saveNew)
  expect(html).not.toContain(en.accounts.new)

  click(en.common.cancel)
  expect(html).toContain('type="search"')
  expect(html).toContain('value="Huda"')
  expect(html).toContain(en.accounts.new)
})

test('the duplicate warning names the button that saves, in both languages', () => {
  for (const language of [english, arabic]) {
    const { t } = language
    live.reset()
    open('Sara', undefined, language)
    click(t.accounts.new)
    click(t.accounts.saveNew)
    expect(html).toContain('role="alert"')
    expect(t.accounts.duplicateWarning).toContain(t.accounts.saveNew)
  }
})

test('Enter in the name or phone box saves the customer and never the form around it', async () => {
  for (const box of [nameBox, phoneBox]) {
    live.reset()
    onSelect.mockReset()
    shown.create = vi.fn(async () => sara)
    open('Huda')
    click(en.accounts.new)

    expect(enter(box())).toHaveBeenCalled()
    await vi.waitFor(() => expect(onSelect).toHaveBeenCalledWith(sara))
    expect(shown.create).toHaveBeenCalledWith({ name: 'Huda', phone: '', note: '' })
  }
})

test('a held Enter is swallowed, composing text is left alone, and the note keeps Enter for a new line', () => {
  open('Huda')
  click(en.accounts.new)

  expect(enter(nameBox(), { repeat: true })).toHaveBeenCalled()
  expect(enter(phoneBox(), { isComposing: true })).not.toHaveBeenCalled()
  expect(shown.create).not.toHaveBeenCalled()
  expect(noteBox().onKeyDown).toBeUndefined()
})

test('Enter in the search box picks the one match', () => {
  open('Sara')
  expect(enter(search())).toHaveBeenCalled()
  expect(onSelect).toHaveBeenCalledWith(sara)
})

test('Enter in the search box with no match opens the new-customer form on that name', () => {
  open('  Huda ')
  expect(enter(search())).toHaveBeenCalled()
  expect(nameBox().value).toBe('Huda')
  expect(onSelect).not.toHaveBeenCalled()
})

test('Enter in the search box does nothing with several matches, and saves only once a customer is chosen', () => {
  open('Sa')
  expect(enter(search())).toHaveBeenCalled()
  expect(onSelect).not.toHaveBeenCalled()
  expect(html).toContain('type="search"')

  live.reset()
  open('Sara', 1)
  expect(enter(search())).not.toHaveBeenCalled()
  // Held down after picking the customer, it must not go on to save.
  expect(enter(search(), { repeat: true })).toHaveBeenCalled()
  expect(enter(search(), { isComposing: true })).not.toHaveBeenCalled()
})
