// A one-time note from a restore to the login screen: the date of the backup the shop went back to, and
// the time zone of the shop that was restored (the date is shown on that shop's clock).
// It lives in sessionStorage, so it never outlives the window. Storage may be missing or blocked,
// and then there is simply no note.

import { DEFAULT_TIME_ZONE } from '../settings/shopSettings'
import { formatDateTime } from './dates'

const KEY = 'safqa.restored'

export interface RestoredNotice {
  /** The backup's date, as Rust sent it. */
  date: string
  /** The restored shop's IANA time zone, or null when none is known. */
  timeZone: string | null
}

/** Keeps the backup's date (as Rust sent it) and the restored shop's time zone until the login screen shows them. */
export function rememberRestored(backupDate: string, timeZone: string | null): void {
  try {
    sessionStorage.setItem(KEY, JSON.stringify({ date: backupDate, timeZone } satisfies RestoredNotice))
  } catch {
    /* storage not available: the login screen just shows no note */
  }
}

function readNotice(stored: string): RestoredNotice | null {
  try {
    const found: unknown = JSON.parse(stored)
    if (typeof found !== 'object' || found === null) return null
    const { date, timeZone } = found as Record<string, unknown>
    if (typeof date !== 'string' || (timeZone !== null && typeof timeZone !== 'string')) return null
    return { date, timeZone }
  } catch {
    return null
  }
}

/** The remembered note, or null. Reading it clears it, so it shows only once. */
export function takeRestored(): RestoredNotice | null {
  try {
    const value = sessionStorage.getItem(KEY)
    sessionStorage.removeItem(KEY)
    return value === null ? null : readNotice(value)
  } catch {
    return null
  }
}

/** A backup's date and time on its own shop's clock. With no zone, or one this device cannot format, the fallback zone. */
export function backupTime(date: string, timeZone: string | null, fallbackZone: string): string {
  if (timeZone !== null) {
    try {
      return formatDateTime(date, timeZone)
    } catch {
      /* a zone name this device cannot format: use the fallback zone */
    }
  }
  return formatDateTime(date, fallbackZone)
}

/** The backup's date and time on the restored shop's clock. With no zone kept, or one this device cannot use, the default zone. */
export function restoredTime({ date, timeZone }: RestoredNotice): string {
  return backupTime(date, timeZone, DEFAULT_TIME_ZONE)
}
