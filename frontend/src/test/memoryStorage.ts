// In-memory stand-ins for localStorage, used by the cart and recorder tests.

function makeStorage(quotaFull: boolean): Storage {
  const data = new Map<string, string>()
  return {
    get length() {
      return data.size
    },
    clear() {
      data.clear()
    },
    getItem(key: string) {
      return data.get(key) ?? null
    },
    key(index: number) {
      return [...data.keys()][index] ?? null
    },
    removeItem(key: string) {
      data.delete(key)
    },
    setItem(key: string, value: string) {
      if (quotaFull) {
        throw new DOMException('The quota has been exceeded.', 'QuotaExceededError')
      }
      data.set(key, String(value))
    },
  }
}

// A working Storage that keeps everything in memory.
export function memoryStorage(): Storage {
  return makeStorage(false)
}

// Same, but setItem always throws a QuotaExceededError (a full disk or private mode).
export function brokenStorage(): Storage {
  return makeStorage(true)
}
