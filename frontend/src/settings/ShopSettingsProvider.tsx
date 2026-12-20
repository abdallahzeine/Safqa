import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { api } from '../api/client'
import { useAuth } from '../auth/AuthContext'
import { readShopSettings, type ShopSettings } from './shopSettings'

export interface ShopSettingsValue {
  /** Cleaned-up settings. Fallback values (shop "Safqa", Arabic, SYP) until `loaded`. */
  settings: ShopSettings
  /** True once this signed-in person's settings have arrived. */
  loaded: boolean
  /** True when the last attempt to load them failed. */
  failed: boolean
  /** Reads them again (after Save on the Settings page, or a failed load). */
  reload: () => Promise<void>
}

const FALLBACK = readShopSettings([])

interface Loaded {
  /** Whose settings `settings` are, so a new sign-in never shows the last person's. */
  key: string | null
  settings: ShopSettings
  failedKey: string | null
}

const ShopSettingsContext = createContext<ShopSettingsValue | null>(null)

/**
 * Loads `settings_get` once someone is signed in, past the change-password screen, and unlocked.
 * It sits above the language provider (the language and currency come from here), so it is
 * always mounted and waits while signed out or locked. Settings already loaded for this sign-in
 * stay visible across a lock and unlock.
 */
export function ShopSettingsProvider({ children }: { children: ReactNode }) {
  const { status, user, locked } = useAuth()
  let key: string | null = null
  if (status?.state === 'ready' && user !== null && !user.must_change_password) {
    key = `${status.dataset_epoch}:${user.id}`
  }
  const activeKey = locked ? null : key

  const [state, setState] = useState<Loaded>({ key: null, settings: FALLBACK, failedKey: null })
  // Only the newest request for the current unlocked sign-in may store a reply; locking invalidates requests in flight.
  const currentKey = useRef(activeKey)
  const latestRequest = useRef(0)
  useEffect(() => {
    currentKey.current = activeKey
    latestRequest.current += 1
    return () => {
      currentKey.current = null
      latestRequest.current += 1
    }
  }, [activeKey])

  const reload = useCallback(async () => {
    if (activeKey === null || currentKey.current !== activeKey) return
    const request = ++latestRequest.current
    try {
      const settings = readShopSettings(await api.getSettings())
      if (currentKey.current === activeKey && latestRequest.current === request) {
        setState({ key: activeKey, settings, failedKey: null })
      }
    } catch {
      if (currentKey.current === activeKey && latestRequest.current === request) {
        setState(prev => ({ ...prev, failedKey: activeKey }))
      }
    }
  }, [activeKey])

  // Data fetch whenever someone signs in or unlocks: an intentional effect (the same as `useLoad`).
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void reload()
  }, [reload])

  const loaded = key !== null && state.key === key
  const failed = key !== null && state.failedKey === key
  const value = useMemo<ShopSettingsValue>(
    () => ({ settings: loaded ? state.settings : FALLBACK, loaded, failed, reload }),
    [loaded, failed, state.settings, reload],
  )

  return <ShopSettingsContext.Provider value={value}>{children}</ShopSettingsContext.Provider>
}

// The hook lives here beside its provider, so Fast Refresh warns about the extra export.
// eslint-disable-next-line react-refresh/only-export-components
export function useShopSettings(): ShopSettingsValue {
  const ctx = useContext(ShopSettingsContext)
  if (!ctx) throw new Error('useShopSettings must be used within ShopSettingsProvider')
  return ctx
}
