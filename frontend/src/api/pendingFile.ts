// Where the recorder keeps requests whose outcome is not known yet. WebView storage may reach the
// disk seconds after it is written, so a crash right after a payment could lose it. Rust keeps the
// list in a file instead, and answers `pending_operations_save` only once the file is on disk.
import { authed } from './client'
import {
  pendingOperationsKey,
  type PendingOperationOwner,
  type PendingOperationStorage,
} from '../utils/pendingOperations'

/** A storage holding one person's list in memory, with `flush` writing it to Rust's file. */
export interface FileStorage extends PendingOperationStorage {
  /** Resolves once the current list is on disk. Rejects if Rust could not save it. */
  flush(): Promise<void>
}

/** True for a storage that must be flushed before a request may be sent. */
export function isFileStorage(storage: PendingOperationStorage | undefined): storage is FileStorage {
  return typeof (storage as Partial<FileStorage> | undefined)?.flush === 'function'
}

/**
 * The file holds a single list (Rust picks the file by dataset and signed-in person), so every key
 * reads and writes the same value. `save` must resolve only when the value is on disk.
 */
export function fileStorage(initial: string | null, save: (value: string | null) => Promise<void>): FileStorage {
  let value = initial
  let saved = initial
  let queue: Promise<void> = Promise.resolve()
  async function write(): Promise<void> {
    const next = value
    if (next === saved) return
    await save(next)
    saved = next
  }
  return {
    getItem: () => value,
    setItem: (_key, next) => {
      value = next
    },
    removeItem: () => {
      value = null
    },
    // Saves run one after another, each with the newest list.
    flush() {
      const run = queue.then(write)
      queue = run.catch(() => undefined)
      return run
    },
  }
}

function oldItem(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

/**
 * Reads this person's saved list from Rust. A list an earlier version left in WebView storage is
 * moved into the file first. `undefined` when the list cannot be read: the recorder then refuses
 * to send anything, rather than risk forgetting a request.
 */
export async function openPendingFile(owner: PendingOperationOwner): Promise<FileStorage | undefined> {
  const save = async (value: string | null) => {
    await authed('pending_operations_save', { value })
  }
  try {
    let initial = await authed('pending_operations_load', {})
    const key = pendingOperationsKey(owner)
    const old = oldItem(key)
    // Only moved when the file is empty: never replace a list Rust already holds.
    if (old !== null && initial === null) {
      await save(old)
      initial = old
      try {
        localStorage.removeItem(key)
      } catch {
        /* left behind: the file already has the list, and this copy is never read again */
      }
    }
    return fileStorage(initial, save)
  } catch {
    return undefined
  }
}
