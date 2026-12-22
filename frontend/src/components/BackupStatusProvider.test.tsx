// When the owner's backup status is asked for, and what a failed or late answer does to it.
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { clearSession, setSession } from '../api/client'
import type { PageId } from '../i18n/types'
import { fake } from '../test/fakeInvoke'
import { draw, unmount } from '../test/hookHarness'
import { BackupStatusProvider } from './BackupStatusProvider'
import type { BackupStatusValue } from './useBackupStatus'

vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  ...(await import('../test/hookHarness')).hooks,
}))
vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))

const onPc = { last_copy_at: '2026-12-22T07:38:00.000000Z', second_folder: false, second_copy_at: null }
const chosen = { ...onPc, second_folder: true }

const render = (owner = true, page: PageId = 'sales') =>
  draw(() => BackupStatusProvider({ owner, page, children: null })).props.value as BackupStatusValue
const arrive = () => vi.advanceTimersByTimeAsync(0)
const asked = () => fake.calls('backup_status').length

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('window', globalThis)
  fake.reset()
  clearSession()
  setSession('7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34')
  fake.reply('backup_status', onPc)
})

afterEach(() => {
  unmount()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

test('asks once after sign-in, and again only when the open page changes', async () => {
  expect(render().status).toBeNull()
  await arrive()
  expect(render().status).toEqual(onPc)
  expect(asked()).toBe(1)

  fake.reply('backup_status', chosen)
  render(true, 'history')
  await arrive()
  expect(render(true, 'history').status).toEqual(chosen)
  expect(asked()).toBe(2)
})

test('never asks for someone who is not the owner', async () => {
  render(false).folderChanged()
  render(false, 'history')
  await vi.advanceTimersByTimeAsync(6000)
  expect(render(false, 'history').status).toBeNull()
  expect(asked()).toBe(0)
})

test('a failed read keeps the last answer', async () => {
  render()
  await arrive()
  fake.fail('backup_status', { code: 'database_busy', message: 'Busy.' })
  render(true, 'history')
  await arrive()
  expect(asked()).toBe(2)
  expect(render(true, 'history').status).toEqual(onPc)
})

test('a late answer to an older question does not replace a newer one', async () => {
  const replies: ((value: unknown) => void)[] = []
  fake.reply('backup_status', () => new Promise((resolve) => replies.push(resolve)))
  render()
  render(true, 'history')
  await arrive()
  replies[1](chosen)
  await arrive()
  replies[0](onPc)
  await arrive()
  expect(render(true, 'history').status).toEqual(chosen)
})

test('"remind me later" lasts across pages until the next sign-in', () => {
  render().remindLater()
  expect(render(true, 'history').dismissed).toBe(true)
  unmount()
  expect(render().dismissed).toBe(false)
})

test('after a folder is chosen it asks at once and again after five seconds', async () => {
  render()
  await arrive()
  render().folderChanged()
  expect(asked()).toBe(2)

  fake.reply('backup_status', { ...chosen, second_copy_at: onPc.last_copy_at })
  await vi.advanceTimersByTimeAsync(4999)
  expect(asked()).toBe(2)
  await vi.advanceTimersByTimeAsync(1)
  expect(asked()).toBe(3)
  expect(render().status?.second_copy_at).toBe(onPc.last_copy_at)
})

test('signing out drops the five-second look', async () => {
  render().folderChanged()
  unmount()
  const before = asked()
  await vi.advanceTimersByTimeAsync(6000)
  expect(asked()).toBe(before)
})
