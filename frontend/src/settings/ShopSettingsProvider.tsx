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
 * Loads `settings_get` once someone is signed in and past the change-password screen.
 * It sits above the language provider (the language and currency come from here), so it
 * is always mounted and simply stays "not loaded" until there is a session.
 */
export function ShopSettingsProvider({ children }: { children: ReactNode }) {
  const { status, user } = useAuth()
  let key: string | null = null
  if (status?.state === 'ready' && user !== null && !user.must_change_password) {
    key = `${status.dataset_epoch}:${user.id}`
  }

  const [state, setState] = useState<Loaded>({ key: null, settings: FALLBACK, failedKey: null })
  // Only the newest sign-in may store a reply.
  const currentKey = useRef(key)
  useEffect(() => {
    currentKey.current = key
  }, [key])

  const reload = useCallback(async () => {
    if (key === null) return
    try {
      const settings = readShopSettings(await api.getSettings())
      if (currentKey.current === key) setState({ key, settings, failedKey: null })
    } catch {
      if (currentKey.current === key) setState(prev => ({ ...prev, failedKey: key }))
    }
  }, [key])

  // Data fetch whenever someone signs in: an intentional effect (the same as `useLoad`).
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
