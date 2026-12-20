import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { errorMessage } from '../api/client'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { fake } from '../test/fakeInvoke'
import { formatDateTime } from '../utils/dates'
import DailyCopiesList from './DailyCopiesList'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ user: null }) }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { timeZone: 'UTC' } }),
}))

const state = vi.hoisted(() => ({
  load: null as null | (() => Promise<unknown>),
  data: [] as unknown[],
  error: null as string | null,
}))

vi.mock('../hooks', () => ({
  useLoad: (load: () => Promise<unknown>) => {
    state.load = load
    return { data: state.data, loading: false, error: state.error, reload: async () => {} }
  },
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

function makeCopies(count: number) {
  const start = Date.UTC(2026, 11, 20, 20, 0, 0)
  return Array.from({ length: count }, (_, index) => {
    const at = new Date(start - index * 86_400_000)
    const day = at.toISOString().slice(0, 10)
    return {
      name: `daily-${day}.sqlite3`,
      created_at: `${at.toISOString().slice(0, 19)}.000000Z`,
    }
  })
}

function renderList(language = english, disabled = false): string {
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <DailyCopiesList disabled={disabled} onPick={() => {}} />
    </LanguageContext.Provider>,
  )
}

async function loadThroughComponent(language = english): Promise<string> {
  renderList(language)
  if (state.load === null) throw new Error('DailyCopiesList did not register a loader')
  try {
    state.data = (await state.load()) as unknown[]
    state.error = null
  } catch (err) {
    state.data = []
    state.error = errorMessage(err, language.t)
  }
  return renderList(language)
}

function buttonTexts(html: string): string[] {
  return [...html.matchAll(/<button[^>]*>(.*?)<\/button>/gs)].map((match) =>
    match[1].replace(/<[^>]*>/g, '').trim(),
  )
}

beforeEach(() => {
  fake.reset()
  state.load = null
  state.data = []
  state.error = null
})

test('shows every daily copy in order when more than 14 exist, inside a scrollable list', async () => {
  const copies = makeCopies(40)
  fake.reply('daily_copies_list', copies)

  const html = await loadThroughComponent(english)
  const expected = copies.map((copy) => formatDateTime(copy.created_at, 'UTC'))

  expect(buttonTexts(html)).toEqual(expected)
  expect(html).not.toContain(en.backup.dailyCopiesFailed)
  expect(html).toMatch(/<ul[^>]*class="[^"]*overflow-y-auto[^"]*"/)
})

test('renders Arabic copy timestamps left-to-right and keeps every copy visible in the list', async () => {
  const copies = makeCopies(18)
  fake.reply('daily_copies_list', copies)

  const html = await loadThroughComponent(arabic)
  const expected = copies.map((copy) => formatDateTime(copy.created_at, 'UTC'))

  expect(buttonTexts(html)).toEqual(expected)
  expect(html.match(/<bdi dir="ltr">/g)).toHaveLength(18)
})

test('shows the empty message when no daily copies exist', async () => {
  fake.reply('daily_copies_list', [])

  const html = await loadThroughComponent(english)

  expect(html).toContain(en.empty.dailyCopiesNone)
  expect(buttonTexts(html)).toEqual([])
})

test('shows the failure alert when loading daily copies fails', async () => {
  fake.fail('daily_copies_list', { code: 'storage_error', message: 'Cannot read backups.' })

  const html = await loadThroughComponent(english)

  expect(html).toContain(en.backup.dailyCopiesFailed)
  expect(html).toContain(en.common.retry)
})
