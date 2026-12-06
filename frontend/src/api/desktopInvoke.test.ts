import { beforeEach, expect, test, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
import { fake } from '../test/fakeInvoke'
import { desktopInvoke } from './desktopInvoke'

beforeEach(() => {
  fake.reset()
})

test('app_status returns the ready status sent by the backend', async () => {
  const ready = {
    state: 'ready',
    schema_version: 1,
    dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80',
    reason: null,
  }
  fake.reply('app_status', ready)

  const status = await desktopInvoke('app_status', { input: {} })

  expect(status).toEqual(ready)
  expect(fake.calls('app_status')).toEqual([{ input: {} }])
})
