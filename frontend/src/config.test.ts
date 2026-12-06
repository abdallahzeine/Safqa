import { afterEach, expect, test, vi } from 'vitest'
import { loadLocalLanguage, loadUiPreferences, saveUiPreferences, updateWindowSize } from './config'
import { memoryStorage } from './test/memoryStorage'

afterEach(() => vi.unstubAllGlobals())

test('an older English preference survives migration to the new viewport preferences', () => {
  const storage = memoryStorage()
  storage.setItem('safqa.lang', 'en')
  vi.stubGlobal('localStorage', storage)
  expect(loadLocalLanguage()).toBe('en')
  expect(loadUiPreferences()).toEqual({
    language: 'en', sidebarPinned: true, windowSize: { width: 1280, height: 800 },
  })
  expect(storage.getItem('safqa.lang')).toBeNull()
  saveUiPreferences({ ...loadUiPreferences(), sidebarPinned: false })
  updateWindowSize(1440.3, 899.8)
  updateWindowSize(0, 1000)
  expect(loadUiPreferences()).toEqual({
    language: 'en', sidebarPinned: false, windowSize: { width: 1440, height: 900 },
  })
  expect(loadLocalLanguage()).toBe('en')
})

test('a damaged preferences file leaves the shop with usable defaults and no local language choice', () => {
  const storage = memoryStorage()
  storage.setItem('safqa.ui', '{"language":')
  vi.stubGlobal('localStorage', storage)
  expect(loadLocalLanguage()).toBeNull()
  expect(loadUiPreferences()).toEqual({
    language: 'ar', sidebarPinned: true, windowSize: { width: 1280, height: 800 },
  })
})
