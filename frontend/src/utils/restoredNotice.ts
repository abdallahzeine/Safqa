// A one-time note from a restore to the login screen: the date of the backup the shop went back to.
// It lives in sessionStorage, so it never outlives the window. Storage may be missing or blocked,
// and then there is simply no note.

const KEY = 'safqa.restored'

/** Keeps the backup's date (as Rust sent it) until the login screen shows it. */
export function rememberRestored(backupDate: string): void {
  try {
    sessionStorage.setItem(KEY, backupDate)
  } catch {
    /* storage not available: the login screen just shows no note */
  }
}

/** The remembered date, or null. Reading it clears it, so it shows only once. */
export function takeRestored(): string | null {
  try {
    const value = sessionStorage.getItem(KEY)
    sessionStorage.removeItem(KEY)
    return value
  } catch {
    return null
  }
}
