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
  activeVariants, api, apiErrorCode, authed, backendError, clearSession, currentSession,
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
  setSession(OWNER_SESSION)
  fake.lose('sale_create')

  const error = await authed('sale_create', {
    client_reference: '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b',
    lines: [{ variant: 3, quantity: 1, expected_unit_price: '10.00' }],
    method: 'cash',
    amount_paid: '10.00',
  }).then(() => null, (reason: unknown) => reason)

  expect(apiErrorCode(error)).toBe('outcome_unknown')
})

test('optional-session calls omit the session when signed out and include it when signed in', async () => {
  const candidate = '72ab26fb-1521-4bc0-9af3-bc718b14fe99'
  const entry = {
    at_utc: '2026-11-29T09:30:00.123456Z',
    kind: 'startup_recovery', code: 'corrupt_database', detail: 'open live database failed',
  }
  fake.reply('candidate_discard', null)
  fake.reply('failure_log_list', [entry])

  await expect(api.candidateDiscard(candidate)).resolves.toBeNull()
  await expect(api.failureLogList()).resolves.toEqual([entry])

  setSession(OWNER_SESSION)
  await expect(api.candidateDiscard(candidate)).resolves.toBeNull()
  setSession(CASHIER_SESSION)
  await expect(api.failureLogList(2)).resolves.toEqual([entry])

  expect(fake.calls('candidate_discard')).toEqual([
    { input: { candidate_id: candidate } },
    { input: { candidate_id: candidate, session_id: OWNER_SESSION } },
  ])
  expect(fake.calls('failure_log_list')).toEqual([
    { input: {} },
    { input: { limit: 2, session_id: CASHIER_SESSION } },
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

test('locking keeps the session id and notifies lock listeners; unlocking notifies listeners only on success', async () => {
  setSession(OWNER_SESSION)
  const locked = vi.fn()
  const unlocked = vi.fn()
  const signedOut = vi.fn()
  const stopLocked = onLocked(locked)
  const stopUnlocked = onUnlocked(unlocked)
  const stopSignedOut = onSignedOut(signedOut)
  try {
    fake.fail('products_list', { code: 'session_locked', message: 'The till is locked. Enter your password to continue.' })
    const error = await api.allProducts().catch((reason: unknown) => reason)
    expect(apiErrorCode(error)).toBe('session_locked')
    expect(errorMessage(error, en)).toBe(en.errors.session_locked)
    expect(currentSession()).toBe(OWNER_SESSION)
    expect(locked).toHaveBeenCalledTimes(1)
    expect(signedOut).not.toHaveBeenCalled()

    fake.fail('auth_unlock', { code: 'invalid_credentials', message: 'Wrong password.' })
    await api.unlock('wrong').catch(() => undefined)
    expect(unlocked).not.toHaveBeenCalled()

    const session = { session_id: OWNER_SESSION, locked: false, user: {
      id: 1, username: 'owner', role: 'admin', is_active: true, must_change_password: false, is_admin: true,
    } }
    fake.reply('auth_unlock', session)
    expect(await api.unlock('password1')).toEqual(session)
    expect(fake.calls('auth_unlock').at(-1)).toEqual({
      request: { session_id: OWNER_SESSION, input: { password: 'password1' } },
    })
    expect(unlocked).toHaveBeenCalledTimes(1)
  } finally {
    stopLocked()
    stopUnlocked()
    stopSignedOut()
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
    expect(message).toBe(en.failureLog.backupFailed)
    expect(detail).toBeUndefined()
    expect(action?.label).toBe(en.failureLog.open)
    expect(navigate).not.toHaveBeenCalled()
    action?.onClick()
    expect(navigate).toHaveBeenCalledExactlyOnceWith('failureLog')
    expect(navigate.mock.results[0]?.value).toBe('failureLog')
    expect(restorePage('failureLog', 'admin')).toBe('failureLog')

    translations = ar
    await emit('safqa:daily-backup-warning', { unrecognized: 1, unverifiable: 0, delete_failed: 0, scan_failed: false })
    expect(notify.mock.calls[1][0]).toBe(ar.failureLog.backupPruning)
    expect(notify.mock.calls[1][2]?.label).toBe(ar.failureLog.open)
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

test('known refusals name the amount or the name from the details', async () => {
  setSession(OWNER_SESSION)
  const refusal = async (error: Record<string, unknown>) => {
    fake.fail('products_list', { message: 'Refused.', ...error })
    return api.allProducts().catch((reason: unknown) => reason)
  }
  const money = (wire: string) => `$${wire}`

  const short = await refusal({ code: 'cash_short', details: { short_by: '5.00' } })
  expect(errorMessage(short, en)).toBe('Not enough cash. 5.00 more is needed.')
  expect(errorMessage(short, en, money)).toBe('Not enough cash. $5.00 more is needed.')

  // The name sits between the Unicode isolates FSI (U+2068) and PDI (U+2069), so it keeps its own direction.
  const duplicate = await refusal({ code: 'duplicate_name', details: { name: 'شاي' } })
  expect(errorMessage(duplicate, en))
    .toBe('A product named \u2068شاي\u2069 already exists. If it is turned off, turn it back on instead.')
  expect(errorMessage(duplicate, ar)).toBe('يوجد بالفعل منتج بهذا الاسم: \u2068شاي\u2069. إذا كان موقوفاً، فأعد تفعيله.')
  const tricky = await refusal({ code: 'duplicate_name', details: { name: "A $& {max} B" } })
  expect(errorMessage(tricky, en)).toContain('\u2068A $& {max} B\u2069')

  const tooLong = await refusal({ code: 'name_too_long', details: { max: 80 } })
  expect(errorMessage(tooLong, en)).toBe('Name is too long (max 80 characters).')
  expect(errorMessage(tooLong, ar)).toBe('الاسم طويل جداً (الحد الأقصى 80 حرفاً).')

  const limit = await refusal({ code: 'credit_limit', details: { limit: '100.00', balance: '90.00' } })
  // One message for a sale and for a debt, so it names neither.
  expect(errorMessage(limit, en, money))
    .toBe('The customer would go over their credit limit. Limit $100.00, current balance $90.00.')
  expect(errorMessage(limit, ar, money))
    .toBe('سيتجاوز العميل حد الدين. الحد $100.00، والرصيد الحالي $90.00.')

  const plain = await refusal({ code: 'validation' })
  expect(errorMessage(plain, en)).toBe(en.errors.validation)
})

test('auth_login and auth_unlock accept too_many_attempts with retry_after_seconds, and the message says how long to wait', async () => {
  const waitPayload = {
    code: 'too_many_attempts',
    message: 'Too many wrong passwords. Wait before trying again.',
    details: { retry_after_seconds: 30 },
  }
  fake.fail('auth_login', waitPayload)
  const loginErr = await api.login('owner', 'password1').catch((reason: unknown) => reason)
  expect(apiErrorCode(loginErr)).toBe('too_many_attempts')
  expect(retryAfterSeconds(loginErr)).toBe(30)
  expect(errorMessage(loginErr, en)).toBe('Too many wrong passwords. Try again in 30 seconds.')
  expect(errorMessage(loginErr, ar)).toBe('كلمات مرور خاطئة كثيرة. حاول مرة أخرى بعد 30 ثانية.')

  setSession(OWNER_SESSION)
  fake.fail('auth_unlock', waitPayload)
  const unlockErr = await api.unlock('password1').catch((reason: unknown) => reason)
  expect(apiErrorCode(unlockErr)).toBe('too_many_attempts')
  expect(retryAfterSeconds(unlockErr)).toBe(30)
  expect(errorMessage(unlockErr, en)).toBe('Too many wrong passwords. Try again in 30 seconds.')

  fake.fail('auth_login', { code: 'invalid_credentials', message: 'Invalid username or password.' })
  const wrong = await api.login('owner', 'nope').catch((reason: unknown) => reason)
  expect(errorMessage(wrong, en)).toBe(en.errors.invalid_credentials)
  expect(errorMessage(wrong, ar)).toBe(ar.errors.invalid_credentials)
})

test('backendError gives the refusal Rust sent and null for every other failure', async () => {
  setSession(OWNER_SESSION)
  fake.fail('products_list', { code: 'validation', message: 'Check the values.', fields: { role: ['Not allowed.'] } })
  const refused = await api.allProducts().catch((reason: unknown) => reason)
  expect(backendError(refused)).toMatchObject({ code: 'validation', fields: { role: ['Not allowed.'] } })

  fake.fail('products_list', { code: 'cash_short', message: 'Short.', details: { short_by: '5.00' } })
  const short = await api.allProducts().catch((reason: unknown) => reason)
  expect(backendError(short)).toMatchObject({ code: 'cash_short', details: { short_by: '5.00' } })

  fake.lose('products_list')
  const lost = await api.allProducts().catch((reason: unknown) => reason)
  expect(apiErrorCode(lost)).toBe('outcome_unknown')
  expect(backendError(lost)).toBeNull()
  expect(backendError(new Error('plain'))).toBeNull()
  expect(backendError(undefined)).toBeNull()
})
