import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { DEFAULT_TIME_ZONE } from '../settings/shopSettings'
import { memoryStorage } from '../test/memoryStorage'
import { formatDateTime } from './dates'
import { rememberRestored, restoredTime, takeRestored } from './restoredNotice'

// A backup taken at 11:00 UTC. A shop on Dubai time (UTC+4, no daylight saving) saw 15:00 on its clock.
const BACKUP = '2026-11-27T11:00:00.123456Z'

beforeEach(() => vi.stubGlobal('sessionStorage', memoryStorage()))
afterEach(() => vi.unstubAllGlobals())

test('the note keeps the restored shop\'s time zone with the backup date and gives both back once', () => {
  rememberRestored(BACKUP, 'Asia/Dubai')

  expect(takeRestored()).toEqual({ date: BACKUP, timeZone: 'Asia/Dubai' })
  expect(takeRestored()).toBeNull()
})

test('a backup with no known zone is remembered with none', () => {
  rememberRestored(BACKUP, null)

  expect(takeRestored()).toEqual({ date: BACKUP, timeZone: null })
})

test('the time is written on the restored shop\'s clock, not on the default zone\'s', () => {
  expect(restoredTime({ date: BACKUP, timeZone: 'Asia/Dubai' })).toBe('27/11/2026 15:00')
  expect(restoredTime({ date: BACKUP, timeZone: 'Europe/London' })).toBe('27/11/2026 11:00')
  expect(restoredTime({ date: BACKUP, timeZone: 'Asia/Dubai' })).not.toBe(formatDateTime(BACKUP, DEFAULT_TIME_ZONE))
})

test('with no zone kept, or one this device cannot use, the time is written in the default zone', () => {
  const inDefault = formatDateTime(BACKUP, DEFAULT_TIME_ZONE)

  expect(restoredTime({ date: BACKUP, timeZone: null })).toBe(inDefault)
  expect(restoredTime({ date: BACKUP, timeZone: 'Mars/Base' })).toBe(inDefault)
})

test('something else left under the note\'s key is no note', () => {
  for (const leftover of ['2026-11-27T11:00:00.123456Z', 'not json', '{"date":5}', '{"date":"x","timeZone":7}', 'null']) {
    sessionStorage.setItem('safqa.restored', leftover)
    expect(takeRestored()).toBeNull()
  }
})
