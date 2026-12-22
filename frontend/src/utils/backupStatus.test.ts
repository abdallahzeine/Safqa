import { expect, test } from 'vitest'
import type { BackupStatus } from '../api/contracts'
import { utcMicrosSchema } from '../api/contracts'
import { backupReminder, lastCopy } from './backupStatus'

const onPc = utcMicrosSchema.parse('2026-12-22T07:38:00.000000Z')
const onSecond = utcMicrosSchema.parse('2026-12-21T18:05:00.000000Z')
const status = (changes: Partial<BackupStatus> = {}): BackupStatus => ({
  last_copy_at: onPc, second_folder: false, second_copy_at: null, ...changes,
})

test('the owner is reminded while the only copies are on this PC', () => {
  expect(backupReminder(status(), false)).toBe(true)
})

test('no reminder before the answer, with a second folder, with nothing to lose yet, or after "remind me later"', () => {
  expect(backupReminder(null, false)).toBe(false)
  expect(backupReminder(status({ second_folder: true }), false)).toBe(false)
  expect(backupReminder(status({ last_copy_at: null }), false)).toBe(false)
  expect(backupReminder(status(), true)).toBe(false)
})

test('the last copy shown is the one on this PC until a second folder is chosen', () => {
  expect(lastCopy(null)).toBeNull()
  expect(lastCopy(status())).toEqual({ place: 'pc', at: onPc })
  expect(lastCopy(status({ last_copy_at: null }))).toEqual({ place: 'pc', at: null })
})

test('with a second folder the last copy shown is the one in that folder, even before it has one', () => {
  expect(lastCopy(status({ second_folder: true, second_copy_at: onSecond }))).toEqual({ place: 'second', at: onSecond })
  expect(lastCopy(status({ second_folder: true }))).toEqual({ place: 'second', at: null })
})
