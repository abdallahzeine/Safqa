// A localStorage that really outlives the window: every call reads and writes one file, so a
// new object over the same file (the app opened again) sees only what was saved to disk.
// Vitest runs in Node; the app's type settings have no Node types.
// @ts-expect-error Node module, test only
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
// @ts-expect-error Node module, test only
import { tmpdir } from 'node:os'
// @ts-expect-error Node module, test only
import { join } from 'node:path'

// A fresh temp folder holding one storage file. Call remove() when the test is done.
export function storageFile(): { file: string; remove: () => void } {
  const folder: string = mkdtempSync(join(tmpdir(), 'safqa-storage-'))
  return {
    file: join(folder, 'localStorage.json'),
    remove: () => rmSync(folder, { recursive: true, force: true }),
  }
}

export function fileStorage(file: string): Storage {
  const read = (): Map<string, string> =>
    new Map(existsSync(file) ? (JSON.parse(readFileSync(file, 'utf8')) as [string, string][]) : [])
  const write = (data: Map<string, string>) => writeFileSync(file, JSON.stringify([...data]))
  const change = (edit: (data: Map<string, string>) => void) => {
    const data = read()
    edit(data)
    write(data)
  }
  return {
    get length() {
      return read().size
    },
    clear: () => change(data => data.clear()),
    getItem: (key: string) => read().get(key) ?? null,
    key: (index: number) => [...read().keys()][index] ?? null,
    removeItem: (key: string) => change(data => void data.delete(key)),
    setItem: (key: string, value: string) => change(data => void data.set(key, String(value))),
  }
}
