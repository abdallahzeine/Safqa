import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react'
import type { ReactNode } from 'react'
import { api, clearSession, onLocked, onSignedOut, setSession } from '../api/client'
import type { AuthSession, PosUser } from '../api/client'
import { openPendingFile } from '../api/pendingFile'
import { createRecorder, type Recorder } from '../api/recorded'
import { clearSavedPage } from '../utils/pageStorage'
import type { BootStatus } from './bootScreen'
import { shouldOpenRecorder } from './recorderOpening'

interface AuthContextValue {
  /** The shop's state. `null` only while the first `app_status` call is running. */
  status: BootStatus | null
  user: PosUser | null
  isAdmin: boolean
  /** Saves sales, debts and drawer entries once. Exists while a user is signed in. */
  recorder: Recorder | null
  /** Asks Rust again (after setup, recovery, import or restore). Returns the new status. */
  refreshStatus: () => Promise<BootStatus>
  login: (username: string, password: string) => Promise<PosUser>
  logout: () => Promise<void>
  /** Changes the password. Rust returns a new session; it replaces the old one. */
  changePassword: (current: string, newPassword: string) => Promise<void>
  /** True while the idle lock covers the till. Rust refuses every other call until unlocked. */
  locked: boolean
  /** Lock now (the idle time ran out). Rust is told too. */
  lock: () => void
  /** The same person's password opens the till again. */
  unlock: (password: string) => Promise<void>
}

const AuthContext = createContext<AuthContextValue | null>(null)

// What the old Django-era screens left in localStorage. Nothing reads these now.
const OLD_KEYS = ['safqa_user', 'safqa_token']

function forgetOldKeys(): void {
  for (const key of OLD_KEYS) {
    try {
      localStorage.removeItem(key)
    } catch {
      /* storage not available: nothing to remove */
    }
  }
}

// The shop's state, and, if Rust still has a session (the window was reloaded), that session.
async function loadBoot(): Promise<{ status: BootStatus; session: AuthSession | null }> {
  let status: BootStatus
  try {
    status = await api.appStatus()
  } catch {
    return { status: { state: 'unavailable', reason: 'storage_error' }, session: null }
  }
  if (status.state !== 'ready') return { status, session: null }
  try {
    return { status, session: await api.me() }
  } catch {
    return { status, session: null }
  }
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<BootStatus | null>(null)
  const [authSession, setAuthSession] = useState<AuthSession | null>(null)
  const user = authSession?.user ?? null

  const applyBoot = useCallback((boot: { status: BootStatus; session: AuthSession | null }) => {
    if (boot.session) setSession(boot.session.session_id, boot.session.user.id)
    else {
      clearSession()
      clearSavedPage()
    }
    setAuthSession(boot.session)
    setStatus(boot.status)
  }, [])

  useEffect(() => {
    forgetOldKeys()
    let live = true
    void loadBoot().then(boot => {
      if (live) applyBoot(boot)
    })
    return () => {
      live = false
    }
  }, [applyBoot])

  // Rust says the session is gone (another sign-in, a restore): back to the login screen.
  useEffect(() => onSignedOut(() => {
    clearSavedPage()
    setAuthSession(null)
  }), [])

  // Rust says the session is locked (idle too long): cover the till until the password is typed.
  useEffect(() => onLocked(() => {
    setAuthSession(current => (current === null || current.locked ? current : { ...current, locked: true }))
  }), [])

  const lock = useCallback(() => {
    setAuthSession(current => (current === null || current.locked ? current : { ...current, locked: true }))
    void api.lock().catch(() => {
      /* Rust locks an idle session by itself anyway */
    })
  }, [])

  const unlock = useCallback(async (password: string) => {
    const session = await api.unlock(password)
    setSession(session.session_id, session.user.id)
    setAuthSession(session)
  }, [])

  const refreshStatus = useCallback(async () => {
    const boot = await loadBoot()
    applyBoot(boot)
    return boot.status
  }, [applyBoot])

  const login = useCallback(async (username: string, password: string) => {
    const session = await api.login(username.trim(), password)
    clearSavedPage()
    setSession(session.session_id, session.user.id)
    setAuthSession(session)
    return session.user
  }, [])

  const logout = useCallback(async () => {
    try {
      await api.logout()
    } catch {
      /* the session may already be gone; sign out here either way */
    }
    clearSession()
    clearSavedPage()
    setAuthSession(null)
  }, [])

  const changePassword = useCallback(async (current: string, newPassword: string) => {
    const session = await api.changePassword(current, newPassword)
    setSession(session.session_id, session.user.id)
    setAuthSession(session)
  }, [])

  const dataset = status?.state === 'ready' ? status.dataset_epoch : null
  const userId = user?.id ?? null
  const sessionId = authSession?.session_id ?? null
  // The recorder starts once this person's saved list of unconfirmed requests is read from disk.
  const recorderKey = dataset && userId && sessionId ? `${dataset}:${userId}:${sessionId}` : null
  const [opened, setOpened] = useState<{ key: string; recorder: Recorder } | null>(null)
  const sessionLocked = authSession?.locked === true
  const openedKey = opened?.key ?? null
  useEffect(() => {
    if (!dataset || !userId || !shouldOpenRecorder(recorderKey, openedKey, sessionLocked)) return
    let live = true
    const owner = { dataset_epoch: dataset, user_id: userId }
    void openPendingFile(owner).then(storage => {
      if (live) setOpened({ key: recorderKey, recorder: createRecorder(owner, storage) })
    })
    return () => {
      live = false
    }
  }, [dataset, userId, recorderKey, openedKey, sessionLocked])
  const recorder = opened !== null && opened.key === recorderKey ? opened.recorder : null

  const value = useMemo<AuthContextValue>(
    () => ({
      status,
      user,
      isAdmin: user?.is_admin === true,
      recorder,
      refreshStatus,
      login,
      logout,
      changePassword,
      locked: authSession?.locked === true,
      lock,
      unlock,
    }),
    [status, user, recorder, refreshStatus, login, logout, changePassword, authSession?.locked, lock, unlock],
  )

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext)
  if (!ctx) throw new Error('useAuth must be used within AuthProvider')
  return ctx
}
