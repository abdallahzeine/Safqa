import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput, type CommandOutput, type PosUser } from '../api/contracts'
import type { BootStatus } from '../auth/bootScreen'
import { ShopSettingsProvider, useShopSettings } from './ShopSettingsProvider'

type SettingRows = CommandOutput<'settings_get'>
type Deferred<T> = {
  promise: Promise<T>
  resolve: (value: T) => void
  reject: (reason?: unknown) => void
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function settingsRows(shopName: string, currency: string, timeZone = 'UTC'): SettingRows {
  const updatedAt = '2026-01-01T00:00:00.000000Z'
  return parseCommandOutput('settings_get', [
    { key: 'shop_name', value: shopName, updated_at: updatedAt },
    { key: 'currency', value: currency, updated_at: updatedAt },
    { key: 'time_zone', value: timeZone, updated_at: updatedAt },
  ])
}

function user(id: number): PosUser {
  return parseCommandOutput('auth_me', {
    session_id: `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`,
    locked: false,
    user: {
      id,
      username: `user-${id}`,
      role: 'user',
      is_active: true,
      must_change_password: false,
      is_admin: false,
    },
  }).user
}

const READY: BootStatus = parseCommandOutput('app_status', {
  state: 'ready',
  dataset_epoch: '00000000-0000-4000-8000-000000000001',
  schema_version: 1,
  reason: null,
})

function depsEqual(prev: readonly unknown[] | undefined, next: readonly unknown[] | undefined): boolean {
  if (prev === undefined || next === undefined || prev.length !== next.length) return false
  return prev.every((value, index) => Object.is(value, next[index]))
}

// Node tests have no DOM runner, so this minimal hook runtime preserves state and runs
// `useEffect` (with dependency comparison and cleanups) between server renders.
const harness = vi.hoisted(() => {
  type EffectSlot = {
    deps: readonly unknown[] | undefined
    cleanup: (() => void) | undefined
  }
  type MemoSlot = {
    deps: readonly unknown[] | undefined
    value: unknown
  }
  type PendingEffect = {
    index: number
    create: () => void | (() => void)
    deps: readonly unknown[] | undefined
  }

  let slots: unknown[] = []
  let cursor = 0
  let pending: PendingEffect[] = []
  let dirty = false
  let draw: (() => void) | null = null

  function nextSlot<T>(initial: () => T): number {
    const index = cursor++
    if (!(index in slots)) slots[index] = initial()
    return index
  }

  function flushEffects() {
    const batch = pending
    pending = []
    for (const item of batch) {
      const slot = slots[item.index] as EffectSlot
      if (slot.deps !== undefined && item.deps !== undefined && depsEqual(slot.deps, item.deps)) continue
      slot.cleanup?.()
      slot.deps = item.deps
      const cleanup = item.create()
      slot.cleanup = typeof cleanup === 'function' ? cleanup : undefined
    }
  }

  function renderLoop() {
    if (!draw) return
    do {
      dirty = false
      cursor = 0
      pending = []
      draw()
      flushEffects()
    } while (dirty)
  }

  return {
    mount(renderFn: () => void) {
      draw = renderFn
      renderLoop()
    },
    rerender() {
      renderLoop()
    },
    reset() {
      for (const slot of slots) {
        if (slot && typeof slot === 'object' && 'cleanup' in slot) {
          (slot as EffectSlot).cleanup?.()
        }
      }
      slots = []
      cursor = 0
      pending = []
      dirty = false
      draw = null
    },
    hooks: {
      useState<T>(initial: T | (() => T)) {
        const index = nextSlot(() => (typeof initial === 'function' ? (initial as () => T)() : initial))
        const set = (next: T | ((value: T) => T)) => {
          const value = typeof next === 'function' ? (next as (value: T) => T)(slots[index] as T) : next
          if (Object.is(value, slots[index])) return
          slots[index] = value
          dirty = true
          if (pending.length === 0) renderLoop()
        }
        return [slots[index] as T, set] as const
      },
      useRef<T>(initial: T) {
        return slots[nextSlot(() => ({ current: initial }))] as { current: T }
      },
      useCallback<T extends (...args: never[]) => unknown>(callback: T, deps?: readonly unknown[]) {
        const index = nextSlot<MemoSlot>(() => ({ deps: undefined, value: callback }))
        const slot = slots[index] as MemoSlot
        if (slot.deps === undefined || !depsEqual(slot.deps, deps)) {
          slot.deps = deps
          slot.value = callback
        }
        return slot.value as T
      },
      useMemo<T>(compute: () => T, deps?: readonly unknown[]) {
        const index = nextSlot<MemoSlot>(() => ({ deps: undefined, value: undefined }))
        const slot = slots[index] as MemoSlot
        if (slot.deps === undefined || !depsEqual(slot.deps, deps)) {
          slot.deps = deps
          slot.value = compute()
        }
        return slot.value as T
      },
      useEffect(create: () => void | (() => void), deps?: readonly unknown[]) {
        const index = nextSlot<EffectSlot>(() => ({ deps: undefined, cleanup: undefined }))
        pending.push({ index, create, deps })
      },
    },
  }
})

const state = vi.hoisted(() => ({
  auth: {
    status: null as BootStatus | null,
    user: null as PosUser | null,
    locked: false,
  },
  getSettings: vi.fn<() => Promise<SettingRows>>(),
}))

vi.mock('react', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react')>()),
  ...harness.hooks,
}))
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => state.auth,
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return { ...original, api: { ...original.api, getSettings: () => state.getSettings() } }
})

interface Observed {
  loaded: boolean
  failed: boolean
  settings: {
    shopName: string
    currency: string
    timeZone: string
  }
}

let seen: Observed

function Consumer() {
  const { loaded, failed, settings } = useShopSettings()
  return (
    <output
      data-loaded={String(loaded)}
      data-failed={String(failed)}
      data-shop={settings.shopName}
      data-currency={settings.currency}
      data-timezone={settings.timeZone}
    />
  )
}

function readAttr(markup: string, name: string): string {
  const match = markup.match(new RegExp(`${name}="([^"]*)"`))
  if (!match) throw new Error(`Missing attribute ${name} in ${markup}`)
  return match[1]
}

function renderWith(auth: typeof state.auth) {
  state.auth = auth
  harness.mount(() => {
    const markup = renderToStaticMarkup(
      <ShopSettingsProvider>
        <Consumer />
      </ShopSettingsProvider>,
    )
    seen = {
      loaded: readAttr(markup, 'data-loaded') === 'true',
      failed: readAttr(markup, 'data-failed') === 'true',
      settings: {
        shopName: readAttr(markup, 'data-shop'),
        currency: readAttr(markup, 'data-currency'),
        timeZone: readAttr(markup, 'data-timezone'),
      },
    }
  })
}

function updateAuth(auth: typeof state.auth) {
  state.auth = auth
  harness.rerender()
}

async function flush() {
  await new Promise(resolve => setTimeout(resolve, 0))
}

beforeEach(() => {
  harness.reset()
  state.auth = { status: READY, user: user(1), locked: false }
  state.getSettings = vi.fn<() => Promise<SettingRows>>()
})

test('signed in and locked makes no settings call, then unlocking loads once with the shop settings', async () => {
  const req = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(req.promise)

  renderWith({ status: READY, user: user(1), locked: true })

  expect(state.getSettings).not.toHaveBeenCalled()
  expect(seen.loaded).toBe(false)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Safqa')
  expect(seen.settings.currency).toBe('SYP')

  updateAuth({ status: READY, user: user(1), locked: false })

  expect(state.getSettings).toHaveBeenCalledTimes(1)
  expect(seen.loaded).toBe(false)
  expect(seen.failed).toBe(false)

  req.resolve(settingsRows('Cedar Roasters', 'USD', 'UTC'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')
  expect(seen.settings.timeZone).toBe('UTC')
})

test('signed in and not locked loads once with the shop settings', async () => {
  const req = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(req.promise)

  renderWith({ status: READY, user: user(1), locked: false })

  expect(state.getSettings).toHaveBeenCalledTimes(1)
  expect(seen.loaded).toBe(false)

  req.resolve(settingsRows('Cedar Roasters', 'JOD', 'Asia/Amman'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('JOD')
  expect(seen.settings.timeZone).toBe('Asia/Amman')
})

test('lock and unlock after settings were loaded keep the shop settings visible without falling back', async () => {
  const first = deferred<SettingRows>()
  const second = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)

  renderWith({ status: READY, user: user(1), locked: false })
  first.resolve(settingsRows('Cedar Roasters', 'USD', 'UTC'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')

  updateAuth({ status: READY, user: user(1), locked: true })

  expect(state.getSettings).toHaveBeenCalledTimes(1)
  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')

  updateAuth({ status: READY, user: user(1), locked: false })

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')

  second.resolve(settingsRows('Cedar Roasters', 'USD', 'UTC'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')
})

test('an in-flight load when the till locks does not fail or block loading after unlock', async () => {
  const first = deferred<SettingRows>()
  const second = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)

  renderWith({ status: READY, user: user(1), locked: false })
  expect(state.getSettings).toHaveBeenCalledTimes(1)

  updateAuth({ status: READY, user: user(1), locked: true })
  first.reject(new Error('session_locked'))
  await flush()

  expect(state.getSettings).toHaveBeenCalledTimes(1)
  expect(seen.loaded).toBe(false)
  expect(seen.failed).toBe(false)

  updateAuth({ status: READY, user: user(1), locked: false })
  expect(state.getSettings).toHaveBeenCalledTimes(2)

  second.resolve(settingsRows('Cedar Roasters', 'EUR', 'Europe/Paris'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('EUR')
})

test('a stale in-flight rejection arriving after unlock does not mark settings failed', async () => {
  const first = deferred<SettingRows>()
  const second = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)

  renderWith({ status: READY, user: user(1), locked: false })
  updateAuth({ status: READY, user: user(1), locked: true })
  updateAuth({ status: READY, user: user(1), locked: false })

  second.resolve(settingsRows('Cedar Roasters', 'USD', 'UTC'))
  await flush()
  first.reject(new Error('session_locked'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('Cedar Roasters')
  expect(seen.settings.currency).toBe('USD')
})

test('only the newest sign-in stores its reply', async () => {
  const first = deferred<SettingRows>()
  const second = deferred<SettingRows>()
  state.getSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)

  renderWith({ status: READY, user: user(1), locked: false })
  updateAuth({ status: READY, user: user(2), locked: false })

  first.resolve(settingsRows('Old Shop', 'LBP', 'Asia/Beirut'))
  await flush()

  expect(seen.loaded).toBe(false)
  expect(seen.settings.shopName).toBe('Safqa')
  expect(seen.settings.currency).toBe('SYP')

  second.resolve(settingsRows('New Shop', 'USD', 'UTC'))
  await flush()

  expect(seen.loaded).toBe(true)
  expect(seen.failed).toBe(false)
  expect(seen.settings.shopName).toBe('New Shop')
  expect(seen.settings.currency).toBe('USD')
})
