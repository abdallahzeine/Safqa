import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { en } from '../i18n/en'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { readShopSettings } from '../settings/shopSettings'
import { findElement, live } from '../test/liveRender'
import SettingsPage from './SettingsPage'

// The owner writes the receipt header and footer the way they do in the app: type lines into the two
// boxes, then press Save. There is no browser here, so React's state hooks are replaced by ones that keep
// their values between two server renders (see test/liveRender.ts), and the parts with state or calls of
// their own are stubbed. The stubs keep what the page gave them (the form) so the test can type and submit.
const shown = vi.hoisted(() => ({
  settings: undefined as unknown,
  form: null as unknown,
  saveSettings: undefined as unknown as (changes: unknown) => Promise<unknown>,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ isAdmin: true }) }))
vi.mock('../components/BackupPanel', () => ({ default: () => null }))
vi.mock('../components/PrintWarning', () => ({ default: () => null }))
vi.mock('../components/RecoveryCodePanel', () => ({ default: () => null }))
vi.mock('../components/useDocumentPrint', () => ({
  useDocumentPrint: () => ({ failure: null, isPrinting: () => false, print: async () => {}, dismissFailure: () => {} }),
}))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: shown.settings, loaded: true, failed: false, reload: async () => {} }),
}))
vi.mock('../hooks', () => ({
  useLoad: () => ({ data: [], loading: false, error: null, reload: async () => {} }),
}))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  // The settings form is the only thing the page puts inside its `Async`.
  Async: ({ children }: { children: ReactNode }) => { shown.form = children; return children },
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return { ...original, api: { ...original.api, saveSettings: (changes: unknown) => shown.saveSettings(changes) } }
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

let html = ''
function show() {
  const draw = () => {
    live.begin()
    shown.form = null
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={english}>
        <SettingsPage openPrinterSettings={() => {}} />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
}

beforeEach(() => {
  live.reset()
  shown.form = null
  shown.settings = readShopSettings([])
  shown.saveSettings = vi.fn(async () => [])
  html = ''
})

type Field = ReturnType<typeof findElement>
const receiptBox = (label: string): Field =>
  findElement(shown.form, (element) => element.props?.['aria-label'] === label)
const typeInto = (field: Field, value: string) => {
  expect(field).not.toBeNull()
  ;(field!.props!.onChange as (event: unknown) => void)({ target: { value } })
}
const pressSave = async () => {
  const form = findElement(shown.form, (element) => element.type === 'form')
  expect(form).not.toBeNull()
  await (form!.props!.onSubmit as (event: unknown) => Promise<void>)({ preventDefault: () => {} })
}
const saveCalls = () => vi.mocked(shown.saveSettings).mock.calls

const HEADER = 'Main Street 4\nTel 0933 123 456'
const FOOTER = 'Returns within 7 days\nThank you!'

test('the receipt header and footer are boxes that take several lines, up to what Rust allows', () => {
  show()

  for (const label of [en.forms.receiptHeader, en.forms.receiptFooter]) {
    const box = receiptBox(label)
    expect(box?.type).toBe('textarea')
    expect(String(box?.props?.className)).toContain('textarea')
    expect(Number(box?.props?.rows)).toBeGreaterThanOrEqual(2)
    expect(Number(box?.props?.rows)).toBeLessThanOrEqual(5)
    expect(box?.props?.maxLength).toBe(2000)
  }
})

test('lines the owner types in the header and footer are sent to be saved with their line breaks', async () => {
  show()
  typeInto(receiptBox(en.forms.receiptHeader), HEADER)
  typeInto(receiptBox(en.forms.receiptFooter), FOOTER)

  // The boxes keep the breaks while the owner types.
  expect(receiptBox(en.forms.receiptHeader)?.props?.value).toBe(HEADER)
  expect(html).toContain(en.settingsPage.unsaved)

  await pressSave()

  expect(saveCalls()).toEqual([[{ receipt_header: HEADER, receipt_footer: FOOTER }]])
})

test('spaces and empty lines around the text are dropped but the lines inside stay', async () => {
  show()
  typeInto(receiptBox(en.forms.receiptHeader), '\n  Main Street 4\n\nTel 0933 123 456  \n')

  await pressSave()

  expect(saveCalls()).toEqual([[{ receipt_header: 'Main Street 4\n\nTel 0933 123 456' }]])
})

test('a saved header with several lines is shown with all of them, and nothing is sent until it is changed', async () => {
  shown.settings = readShopSettings([
    { key: 'receipt_header', value: HEADER },
    { key: 'receipt_footer', value: 'Thank you!' },
  ])
  show()

  expect(receiptBox(en.forms.receiptHeader)?.props?.value).toBe(HEADER)
  expect(html).not.toContain(en.settingsPage.unsaved)
  await pressSave()
  expect(saveCalls()).toHaveLength(0)
})

const lockSwitch = (): Field => findElement(shown.form, (element) => element.props?.type === 'checkbox' && element.props?.['aria-label'] === en.settingsPage.idleSwitch)
const minutesBox = (): Field => findElement(shown.form, (element) => element.props?.inputMode === 'numeric')
const flip = (on: boolean) => (lockSwitch()!.props!.onChange as (event: unknown) => void)({ target: { checked: on } })
const saved = (minutes: string) => readShopSettings([{ key: 'idle_lock_minutes', value: minutes }])

test('switching the automatic lock off hides the minutes, warns, and saves 0', async () => {
  show()
  expect(lockSwitch()?.props?.checked).toBe(true)
  expect(minutesBox()?.props?.value).toBe('10')
  expect(html).not.toContain(en.settingsPage.idleOffWarning)

  flip(false)

  expect(lockSwitch()?.props?.checked).toBe(false)
  expect(minutesBox()).toBeNull()
  expect(html).toContain(en.settingsPage.idleOffWarning)
  expect(html).toContain(en.settingsPage.unsaved)
  await pressSave()
  expect(saveCalls()).toEqual([[{ idle_lock_minutes: '0' }]])
})

test('switching it on again brings back the minutes from before', () => {
  show()
  typeInto(minutesBox(), '25')

  flip(false)
  flip(true)

  expect(minutesBox()?.props?.value).toBe('25')
})

test('a shop with the lock off shows it off, and switching it on offers 10 minutes', async () => {
  shown.settings = saved('0')
  show()
  expect(lockSwitch()?.props?.checked).toBe(false)
  expect(minutesBox()).toBeNull()
  expect(html).not.toContain(en.settingsPage.unsaved)

  flip(true)

  expect(minutesBox()?.props?.value).toBe('10')
  await pressSave()
  expect(saveCalls()).toEqual([[{ idle_lock_minutes: '10' }]])
})

test('with the switch on an empty box, or a typed 0, is refused and the switch stays on', async () => {
  show()
  for (const wrong of ['', '0', '61']) {
    typeInto(minutesBox(), wrong)
    expect(lockSwitch()?.props?.checked).toBe(true)
    expect(minutesBox()?.props?.value).toBe(wrong)
    await pressSave()
    expect(minutesBox()?.props?.['aria-invalid'], wrong).toBe(true)
  }
  expect(saveCalls()).toHaveLength(0)
})
