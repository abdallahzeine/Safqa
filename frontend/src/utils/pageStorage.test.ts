import { afterEach, expect, test, vi } from 'vitest'
import { memoryStorage } from '../test/memoryStorage'
import { clearSavedPage, readSavedPage, savePage } from './pageStorage'
import { rememberRestored, takeRestored } from './restoredNotice'

afterEach(() => vi.unstubAllGlobals())

test('restored backup date appears once while the selected page persists until sign-out', () => {
  vi.stubGlobal('sessionStorage', memoryStorage())
  const date = '2026-11-27T15:31:42.123000Z'
  savePage('history')
  rememberRestored(date, 'Asia/Riyadh')
  expect(takeRestored()).toEqual({ date, timeZone: 'Asia/Riyadh' })
  expect(takeRestored()).toBeNull()
  expect(readSavedPage()).toBe('history')
  clearSavedPage()
  expect(readSavedPage()).toBeNull()
})

test('blocked session storage leaves no old page or restore notice to show', () => {
  vi.stubGlobal('sessionStorage', undefined)
  savePage('history')
  rememberRestored('2026-11-27T15:31:42.123000Z', 'Asia/Riyadh')
  clearSavedPage()
  expect(readSavedPage()).toBeNull()
  expect(takeRestored()).toBeNull()
})
