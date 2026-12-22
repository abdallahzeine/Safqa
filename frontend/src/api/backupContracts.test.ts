// What the window sends for the two read-only commands, and which replies it accepts.
import { beforeEach, expect, test, vi } from 'vitest'
import { fake } from '../test/fakeInvoke'
import { api, apiErrorCode, clearSession, setSession } from './client'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const request = { request: { session_id: sessionId, input: {} } }
const status = { last_copy_at: '2026-12-22T07:38:00.000000Z', second_folder: true, second_copy_at: null }

beforeEach(() => {
  fake.reset()
  clearSession()
  setSession(sessionId)
})

const refusal = (call: Promise<unknown>) => call.then(() => 'accepted', apiErrorCode)

test('pending_operations_others sends an empty input and takes a plain yes or no', async () => {
  fake.reply('pending_operations_others', true)
  await expect(api.pendingOthers()).resolves.toBe(true)
  fake.reply('pending_operations_others', false)
  await expect(api.pendingOthers()).resolves.toBe(false)
  expect(fake.calls('pending_operations_others')).toEqual([request, request])

  fake.reply('pending_operations_others', { others: true, username: 'ليلى' })
  await expect(refusal(api.pendingOthers())).resolves.toBe('invalid_response')
})

test('backup_status sends an empty input and takes exactly its three facts', async () => {
  fake.reply('backup_status', status)
  await expect(api.backupStatus()).resolves.toEqual(status)
  expect(fake.calls('backup_status')).toEqual([request])

  for (const reply of [
    { last_copy_at: null, second_folder: false },
    { ...status, path: 'E:\\copies' },
    { ...status, second_copy_at: 'yesterday' },
  ]) {
    fake.reply('backup_status', reply)
    await expect(refusal(api.backupStatus()), JSON.stringify(reply)).resolves.toBe('invalid_response')
  }
})
