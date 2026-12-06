import { beforeEach, expect, test, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', async (importOriginal) => {
  const core = await importOriginal<typeof import('@tauri-apps/api/core')>()
  const fakeCore = await import('../test/fakeInvoke')
  return {
    ...core,
    invoke: (command: string, args?: Parameters<typeof core.invoke>[1]) =>
      command.startsWith('plugin:event|') ? core.invoke(command, args) : fakeCore.invoke(command, args),
  }
})
import { emit } from '@tauri-apps/api/event'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { fake } from '../test/fakeInvoke'
import {
  activeVariants, api, apiErrorCode, authed, clearSession, currentSession,
  errorMessage, onLocked, onSignedOut, onUnlocked, parseAuditDetails, retryAfterSeconds, setSession, variantLabel,
} from './client'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { commandSchemas } from './contracts'
import type { ToastValue } from '../components/useToast'
import { restorePage } from '../utils/restorePage'
import { subscribeToDailyBackupWarnings } from './dailyBackupWarnings'

const OWNER_SESSION = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const CASHIER_SESSION = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'

beforeEach(() => {
  fake.reset()
  clearSession()
})

test('a lost reply to sale_create is reported as outcome_unknown', async () => {
  setSession('7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34')
  fake.lose('sale_create')

  const error = await authed('sale_create', {
    client_reference: '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b',
    lines: [{ variant: 3, quantity: 1, expected_unit_price: '10.00' }],
    method: 'cash',
    amount_paid: '10.00',
  }).then(() => null, (reason: unknown) => reason)

  expect(apiErrorCode(error)).toBe('outcome_unknown')
})

test('saving the receipt footer sends the owner session and returns the exact Arabic setting', async () => {
  setSession(OWNER_SESSION)
  const settings = [{
    key: 'receipt_footer',
    value: 'شكراً لزيارتكم',
    updated_at: '2026-11-29T09:30:00.000000Z',
  }]
  fake.reply('settings_save', settings)

  await expect(api.saveSettings({ receipt_footer: 'شكراً لزيارتكم' })).resolves.toEqual(settings)
  expect(fake.calls('settings_save')).toEqual([{
    request: {
      session_id: OWNER_SESSION,
      input: { values: { receipt_footer: 'شكراً لزيارتكم' } },
    },
  }])
})

test('discarding a backup preview places the optional session inside the request input', async () => {
  const candidate = '72ab26fb-1521-4bc0-9af3-bc718b14fe99'
  fake.reply('candidate_discard', null)
  await expect(api.candidateDiscard(candidate)).resolves.toBeNull()
  setSession(OWNER_SESSION)
  await expect(api.candidateDiscard(candidate)).resolves.toBeNull()
  expect(fake.calls('candidate_discard')).toEqual([
    { input: { candidate_id: candidate } },
    { input: { candidate_id: candidate, session_id: OWNER_SESSION } },
  ])
})

test('a delayed reply from the owner cannot sign out the next cashier', async () => {
  setSession(OWNER_SESSION)
  let rejectOwner: (error: unknown) => void = () => {}
  fake.reply('products_list', () => new Promise((_, reject) => { rejectOwner = reject }))
  const signedOut = vi.fn()
  const unsubscribe = onSignedOut(signedOut)
  try {
    const previous = api.allProducts({ search: 'شاي' })
    await vi.waitFor(() => expect(fake.calls('products_list')).toHaveLength(1))
    setSession(CASHIER_SESSION)
    rejectOwner({ code: 'stale_session', message: 'Sign in again.' })
    const error = await previous.catch((reason: unknown) => reason)
    expect(apiErrorCode(error)).toBe('stale_session')
    expect(currentSession()).toBe(CASHIER_SESSION)
    expect(signedOut).toHaveBeenCalledTimes(0)

    fake.fail('products_list', { code: 'unauthenticated', message: 'Sign in to continue.' })
    const expired = await api.allProducts().catch((reason: unknown) => reason)
    expect(apiErrorCode(expired)).toBe('unauthenticated')
    expect(errorMessage(expired, ar)).toBe(ar.errors.unauthenticated)
    expect(currentSession()).toBeNull()
    expect(signedOut).toHaveBeenCalledTimes(1)
  } finally {
    unsubscribe()
  }
})

test('a locked session keeps its id, tells the lock listeners and asks for the password', async () => {
  setSession(OWNER_SESSION)
  const locked = vi.fn()
  const signedOut = vi.fn()
  const stopLocked = onLocked(locked)
  const stopSignedOut = onSignedOut(signedOut)
  try {
    fake.fail('products_list', { code: 'session_locked', message: 'The till is locked. Enter your password to continue.' })
    const error = await api.allProducts().catch((reason: unknown) => reason)
    expect(apiErrorCode(error)).toBe('session_locked')
    expect(errorMessage(error, en)).toBe(en.errors.session_locked)
    expect(currentSession()).toBe(OWNER_SESSION)
    expect(locked).toHaveBeenCalledTimes(1)
    expect(signedOut).not.toHaveBeenCalled()

    const session = { session_id: OWNER_SESSION, locked: false, user: {
      id: 1, username: 'owner', role: 'admin', is_active: true, must_change_password: false, is_admin: true,
    } }
    fake.reply('auth_unlock', session)
    expect(await api.unlock('password1')).toEqual(session)
    expect(fake.calls('auth_unlock')).toEqual([{ request: { session_id: OWNER_SESSION, input: { password: 'password1' } } }])
  } finally {
    stopLocked()
    stopSignedOut()
  }
})

test('a successful unlock tells the unlock listeners, so unconfirmed requests are looked up again', async () => {
  setSession(OWNER_SESSION)
  const unlocked = vi.fn()
  const stop = onUnlocked(unlocked)
  try {
    fake.fail('auth_unlock', { code: 'invalid_credentials', message: 'Wrong password.' })
    await api.unlock('wrong').catch(() => undefined)
    expect(unlocked).not.toHaveBeenCalled()

    fake.reply('auth_unlock', { session_id: OWNER_SESSION, locked: false, user: {
      id: 1, username: 'owner', role: 'admin', is_active: true, must_change_password: false, is_admin: true,
    } })
    await api.unlock('password1')
    expect(unlocked).toHaveBeenCalledTimes(1)
  } finally {
    stop()
  }
})

test('forgot owner password is a public call and a wait says how long', async () => {
  fake.reply('auth_recover', { username: 'owner', recovery_code: '7K3M-0QX9-B2RT-H8VW' })
  expect(await api.recover('7k3m 0qx9 b2rt h8vw', 'brandnew1')).toEqual({ username: 'owner', recovery_code: '7K3M-0QX9-B2RT-H8VW' })
  expect(fake.calls('auth_recover')).toEqual([{ input: { recovery_code: '7k3m 0qx9 b2rt h8vw', new_password: 'brandnew1' } }])
  fake.fail('auth_recover', { code: 'too_many_attempts', message: 'Too many wrong codes.', details: { retry_after_seconds: 45 } })
  const error = await api.recover('x', 'brandnew1').catch((reason: unknown) => reason)
  expect(apiErrorCode(error)).toBe('too_many_attempts')
  expect(retryAfterSeconds(error)).toBe(45)
  expect(retryAfterSeconds(new Error('other'))).toBeNull()
})

test('the selling screen keeps the active size and its Arabic label', () => {
  const large = { id: 22, product: 9, name: 'كبير', price: '1.25', is_active: true, sort_order: 1 }
  const small = { id: 21, product: 9, name: 'صغير', price: '0.75', is_active: false, sort_order: 0 }
  const product = commandSchemas.products_list.output.element.parse({
    id: 9, name: 'شاي', category: 'مشروبات', price: '1.25', is_active: true,
    created_at: '2026-11-29T09:30:00.000000Z', updated_at: '2026-11-29T09:30:00.000000Z',
    variants: [small, large],
  })
  expect(activeVariants(product)).toEqual([large])
  expect(variantLabel(product.name, ' كبير ')).toBe('شاي (كبير)')
  expect(variantLabel(product.name, ' ')).toBe('شاي')
  expect(parseAuditDetails('{"customer_name":"أحمد","amount":"45.25"}')).toEqual({
    customer_name: 'أحمد', amount: '45.25',
  })
  expect(parseAuditDetails('["45.25"]')).toBeNull()
  expect(parseAuditDetails('{')).toBeNull()
})

test('client contract: first-run restore sends public calls and holds no session', async () => {
  const epoch = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'
  const recovery = { state: 'recovery', schema_version: 2, dataset_epoch: null, reason: 'corrupt_database' }
  const ready = { state: 'ready', schema_version: 2, dataset_epoch: epoch, reason: null }
  const time = '2026-11-27T15:31:42.123000Z'
  const name = 'daily-2026-11-27.sqlite3'
  const preview = {
    candidate_id: '72ab26fb-1521-4bc0-9af3-bc718b14fe99',
    kind: 'backup_restore',
    source_filename: name,
    schema_version: 2,
    backup_created_at: time,
    shop_name: 'بقالة الياسمين',
    counts: { products: 12, sales: 47, users: 2, open_debts: 3 },
    anomalies: [],
    report_path: '',
    requires_owner_login: true,
  }
  fake.reply('app_status', recovery)
  fake.reply('daily_copies_list', [{ name, created_at: time }])
  fake.reply('restore_prepare', preview)
  fake.reply('restore_apply', ready)
  fake.reply('recovery_retry', ready)

  await expect(api.appStatus()).resolves.toEqual(recovery)
  await expect(api.dailyCopiesList()).resolves.toEqual([{ name, created_at: time }])
  await expect(api.restorePrepare({ daily_copy: name })).resolves.toEqual(preview)
  const credentials = { username: 'owner', password: 'morning9' }
  const input = { candidate_id: preview.candidate_id, ...credentials }
  await expect(api.restoreApply(input)).resolves.toEqual(ready)
  expect(fake.calls('restore_prepare')).toEqual([{ input: { daily_copy: name } }])
  expect(fake.calls('restore_apply')).toEqual([{ input }])
  expect(currentSession()).toBeNull()
  await expect(api.recoveryRetry()).resolves.toEqual(ready)
  expect(fake.calls('recovery_retry')).toEqual([{ input: {} }])
})

// The replies are written by the test, so this proves only the requests and reply validation.
// The same sequence runs against a real shop in src-tauri/tests/drawer.rs.
test('client contract: closing the drawer and reading it back send the count, note and drawer', async () => {
  setSession(OWNER_SESSION)
  const opened = '2026-11-29T08:30:00.000000Z'
  const closed = '2026-11-29T16:30:00.000000Z'
  const session = {
    id: 6, status: 'closed', opened_at: opened, closed_at: closed,
    opening_float: '25.00', opening_difference: '-1.50', closing_count: '20.00', expected_total: '20.25', difference: '-0.25',
    opened_by: 7, opened_by_username: 'sara', closed_by: 7, closed_by_username: 'sara',
    opening_note: '', closing_note: 'عد المساء',
  }
  const summary = {
    opening: '25.00', sales_cash_total: '0.00', sales_cash_count: 0,
    debt_cash_total: '0.00', debt_cash_count: 0, cash_in_total: '0.00',
    cash_out_total: '4.75', expected: '20.25', counted: '20.00', difference: '-0.25',
  }
  const movement = {
    id: 17, session: 6, kind: 'cash_out', amount: '4.75', reason: 'أكياس ورقية', method: 'cash',
    sale: null, sale_payment: null, debt_payment: null, created_by: 7, occurred_at: opened,
  }
  fake.reply('register_close', { session, summary, duplicate: false })
  fake.reply('register_current', { session: null, summary: null, last_counted_total: '20.00' })
  fake.reply('register_sessions', [session])
  fake.reply('register_movements', [movement])
  await expect(api.closeRegister(6, '20.00', 'عد المساء')).resolves.toEqual({ session, summary, duplicate: false })
  await expect(api.getCurrentRegister()).resolves.toEqual({ session: null, summary: null, last_counted_total: '20.00' })
  await expect(api.allRegisterSessions()).resolves.toEqual([session])
  await expect(api.allRegisterMovements(6)).resolves.toEqual([movement])
  await expect(api.allRegisterMovements()).resolves.toEqual([movement])
  expect(fake.calls('register_close')).toEqual([{
    request: { session_id: OWNER_SESSION, input: { id: 6, counted_total: '20.00', note: 'عد المساء' } },
  }])
  expect(fake.calls('register_movements')).toEqual([
    { request: { session_id: OWNER_SESSION, input: { session: 6 } } },
    { request: { session_id: OWNER_SESSION, input: {} } },
  ])
})

test('the blind drawer flow asks for no live totals and reads the last count', async () => {
  setSession(OWNER_SESSION)
  const current = { session: null, summary: null, last_counted_total: '20.00' }
  fake.reply('register_current', current)
  await expect(api.getCurrentRegister({ blind: true })).resolves.toEqual(current)
  expect(fake.calls('register_current')).toEqual([{
    request: { session_id: OWNER_SESSION, input: { blind: true } },
  }])
})

test('an invalid cash count or a missing session cannot reach the store', async () => {
  const signedOut = await api.closeRegister(6, '20.00').catch((reason: unknown) => reason)
  expect(apiErrorCode(signedOut)).toBe('unauthenticated')
  setSession(OWNER_SESSION)
  const badCents = await api.closeRegister(6, '20.001').catch((reason: unknown) => reason)
  expect(apiErrorCode(badCents)).toBe('invalid_request')
  expect(fake.calls('register_close')).toEqual([])
  expect(currentSession()).toBe(OWNER_SESSION)
})

test('the cashier sees a warning when the daily backup fails and can open the failure log from it', async () => {
  vi.stubGlobal('window', { crypto: globalThis.crypto })
  mockIPC(() => undefined, { shouldMockEvents: true })
  const notify = vi.fn<ToastValue['notify']>()
  const navigate = vi.fn((page: string) => restorePage(page, 'user'))
  let translations = en
  const unsubscribe = subscribeToDailyBackupWarnings({ translations: () => translations, notify, navigate })
  try {
    await emit('safqa:daily-backup-warning', { code: 'invalid_backup' })
    expect(notify).toHaveBeenCalledOnce()
    const [message, detail, action] = notify.mock.calls[0]
    expect(message).toBe("Today's backup copy failed")
    expect(detail).toBeUndefined()
    expect(action?.label).toBe('Open failure log')
    expect(navigate).not.toHaveBeenCalled()
    action?.onClick()
    expect(navigate).toHaveBeenCalledExactlyOnceWith('failureLog')
    expect(navigate.mock.results[0]?.value).toBe('failureLog')
    expect(restorePage('failureLog', 'admin')).toBe('failureLog')

    translations = ar
    await emit('safqa:daily-backup-warning', { unrecognized: 1, unverifiable: 0, delete_failed: 0, scan_failed: false })
    expect(notify.mock.calls[1][0]).toBe('تعذّر تنظيف بعض النسخ الاحتياطية القديمة')
    expect(notify.mock.calls[1][2]?.label).toBe('افتح سجل الأعطال')
    await emit('safqa:daily-backup-warning', { secondary_code: 'storage_full' })
    expect(notify.mock.calls[2][0]).toBe(ar.failureLog.secondaryFailed)
    expect(notify.mock.calls[2][2]?.label).toBe(ar.failureLog.open)
    await emit('safqa:daily-backup-warning', { unrecognized: '1' })
    expect(notify).toHaveBeenCalledTimes(3)
    unsubscribe()
    await emit('safqa:daily-backup-warning', { code: 'invalid_backup' })
    expect(notify).toHaveBeenCalledTimes(3)
  } finally {
    unsubscribe()
    clearMocks()
    vi.unstubAllGlobals()
  }
})

test('reading the failure log sends a session only when one is available', async () => {
  const entry = {
    at_utc: '2026-11-29T09:30:00.123456Z',
    kind: 'startup_recovery', code: 'corrupt_database', detail: 'open live database failed',
  }
  fake.reply('failure_log_list', [entry])
  await expect(api.failureLogList()).resolves.toEqual([entry])
  setSession(CASHIER_SESSION)
  await expect(api.failureLogList(2)).resolves.toEqual([entry])
  expect(fake.calls('failure_log_list')).toEqual([
    { input: {} },
    { input: { limit: 2, session_id: CASHIER_SESSION } },
  ])
})
