import { expect, test } from 'vitest'
import { commandSchemas } from '../api/contracts'
import { bootScreen, recoveryMessageKey } from './bootScreen'

test('first run, recovery and mandatory password change each show the correct screen', () => {
  const cashier = commandSchemas.auth_login.output.parse({
    session_id: '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34',
    user: { id: 14, username: 'ليلى', role: 'user', is_active: true, must_change_password: true, is_admin: false },
    locked: false,
  }).user
  const ready = commandSchemas.app_status.output.parse({
    state: 'ready', schema_version: 2, dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80', reason: null,
  })
  expect(bootScreen({
    state: 'first_run', schema_version: null, dataset_epoch: null, reason: 'missing_database',
  }, null)).toBe('setup')
  expect(bootScreen({
    state: 'recovery', schema_version: 2, dataset_epoch: null, reason: 'corrupt_database',
  }, cashier)).toBe('recovery')
  expect(bootScreen({ state: 'unavailable', reason: 'storage_error' }, null)).toBe('recovery')
  expect(recoveryMessageKey('corrupt_database')).toBe('recovery.corrupt_database')
  expect(bootScreen(ready, null)).toBe('login')
  expect(bootScreen(ready, cashier)).toBe('force-change')
  expect(bootScreen(ready, { ...cashier, must_change_password: false })).toBe('app')
})
