import type { AppStatus, PosUser } from '../api/contracts'

export type RecoveryReason = Extract<AppStatus, { state: 'recovery' }>['reason']

/** `app_status`, or "unavailable" when the call itself failed (treated like a recovery). */
export type BootStatus = AppStatus | { state: 'unavailable'; reason: 'storage_error' }

export type BootScreenName = 'setup' | 'recovery' | 'login' | 'force-change' | 'app'

/** Which screen the window shows, from the shop's state and who is signed in. */
export function bootScreen(status: BootStatus, user: PosUser | null): BootScreenName {
  if (status.state === 'first_run') return 'setup'
  if (status.state !== 'ready') return 'recovery'
  if (user === null) return 'login'
  return user.must_change_password ? 'force-change' : 'app'
}

/** The translation key that explains a recovery reason, e.g. `recovery.corrupt_database`. */
export function recoveryMessageKey(reason: RecoveryReason): `recovery.${RecoveryReason}` {
  return `recovery.${reason}`
}
