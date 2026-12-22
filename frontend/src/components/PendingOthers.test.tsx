// The notice that another person has a request that was never confirmed.
import type { Context, ReactElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { api, clearSession, setSession } from '../api/client'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { fake } from '../test/fakeInvoke'
import { draw, unmount } from '../test/hookHarness'
import { findElement } from '../test/liveRender'
import PendingBanner, { PendingProvider } from './PendingBanner'

const app = vi.hoisted(() => ({
  language: null as unknown,
  recorder: null as unknown,
  // When set, stands in for the context the banner reads, so its elements can be pressed.
  context: undefined as unknown,
}))

vi.mock('react', async (original) => {
  const actual = await original<typeof import('react')>()
  return {
    ...actual,
    ...(await import('../test/hookHarness')).hooks,
    useContext: <T,>(context: Context<T>) => (app.context as T) ?? actual.useContext(context),
  }
})
vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ recorder: app.recorder }) }))
vi.mock('../cart/CartProvider', () => ({ useCart: () => ({ clear: () => {}, setDraft: () => {} }) }))
vi.mock('./useBanner', () => ({ useBanner: () => ({ showError: () => {}, clearError: () => {} }) }))
vi.mock('../i18n/useFormat', () => ({ useFormat: () => ({ money: String, formatError: String }) }))
vi.mock('../i18n/useLanguage', () => ({ useLanguage: () => app.language }))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const recorder = () => ({ resolve: async () => [], onUnsettled: () => () => {} })
const provider = () => draw(() => PendingProvider({ children: <PendingBanner /> }))
const shown = () => renderToStaticMarkup(provider())
const arrive = () => new Promise((resolve) => setTimeout(resolve, 0))
const asked = () => fake.calls('pending_operations_others').length

beforeEach(() => {
  unmount()
  fake.reset()
  clearSession()
  setSession(sessionId)
  app.language = { t: en }
  app.recorder = null
  app.context = undefined
})

test('asked once after sign-in, and shown even with nothing of one’s own waiting', async () => {
  fake.reply('pending_operations_others', true)
  expect(shown()).toBe('')
  await arrive()
  const html = shown()
  expect(html).toContain('Another person has an unconfirmed request. Check History before entering it again.')
  expect(html).toContain('alert-warning alert-soft')
  expect(html.match(/<button[^>]*>(.*?)<\/button>/g)).toHaveLength(1)
  expect(html).toContain(`>${en.common.close}</button>`)
  expect(fake.calls('pending_operations_others')).toEqual([{ request: { session_id: sessionId, input: {} } }])

  app.language = { t: ar }
  expect(shown()).toContain('لدى شخص آخر عملية غير مؤكدة. راجع سجل المبيعات قبل إدخالها مرة أخرى.')
})

test('nothing is shown when nobody else is waiting, or when the question fails', async () => {
  fake.reply('pending_operations_others', false)
  shown()
  await arrive()
  expect(shown()).toBe('')

  unmount()
  fake.fail('pending_operations_others', { code: 'storage_error', message: 'Cannot read.' })
  shown()
  await arrive()
  expect(shown()).toBe('')
  expect(asked()).toBe(2)
})

test('closing it hides it, and neither unlocking nor a new password asks again', async () => {
  fake.reply('pending_operations_others', true)
  app.recorder = recorder()
  shown()
  await arrive()

  app.context = provider().props.value
  const banner = PendingBanner() as ReactElement
  const close = findElement(banner, (element) => element.props?.children === en.common.close)
  ;(close!.props!.onClick as () => void)()
  app.context = undefined
  expect(shown()).toBe('')

  fake.reply('auth_unlock', {
    session_id: sessionId,
    user: { id: 1, username: 'owner', role: 'admin', is_active: true, must_change_password: false, is_admin: true },
    locked: false,
  })
  await api.unlock('morning9')
  app.recorder = recorder()
  shown()
  await arrive()
  expect(shown()).toBe('')
  expect(asked()).toBe(1)
})
