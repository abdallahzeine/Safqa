import { afterEach, beforeEach, expect, test, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
import { fake } from '../test/fakeInvoke'
import { memoryStorage } from '../test/memoryStorage'
import { api, apiErrorCode, clearSession, setSession } from './client'
import { appStatusSchema, idSchema } from './contracts'
import { pendingOperationsKey } from '../utils/pendingOperations'
import { openPendingFile } from './pendingFile'
import { createRecorder } from './recorded'

const SESSION = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const REFERENCE = '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b'

const ready = appStatusSchema.parse({
  state: 'ready',
  schema_version: 1,
  dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80',
  reason: null,
})
if (ready.state !== 'ready') throw new Error('the fixture must be a ready status')
const owner = { dataset_epoch: ready.dataset_epoch, user_id: idSchema.parse(7) }

const saleInput = {
  client_reference: REFERENCE,
  lines: [{ variant: 3, quantity: 1, expected_unit_price: '10.00' }],
  method: 'cash' as const,
  amount_paid: '10.00',
}
const stored = JSON.stringify({ owner, operations: [{ command: 'sale_create', input: saleInput }] })

type Saved = { request: { input: { value: string | null } } }
const savedValues = () => fake.calls('pending_operations_save').map(call => (call as Saved).request.input.value)
// The request references in each list Rust was asked to save (null: the list was cleared).
const savedReferences = () => savedValues().map(value =>
  value === null ? null : (JSON.parse(value) as { operations: { input: { client_reference: string } }[] })
    .operations.map(operation => operation.input.client_reference))

const created = {
  sale: {
    id: 41,
    order_number: 12,
    occurred_at: '2026-11-22T10:15:00.000000Z',
    total: '10.00',
    status: 'paid',
    method: 'cash',
    amount_paid: '10.00',
    remaining: '0.00',
    created_by: 7,
    created_by_username: 'ali',
    is_cancelled: false,
    client_reference: REFERENCE,
    notes: '',
    items: [{
      id: 80, sale: 41, product: 5, product_name: 'Tea', variant: 3, variant_name: 'Large',
      unit_price: '10.00', quantity: 1, line_total: '10.00',
    }],
    returns: [],
    payments: [{
      id: 90, sale: 41, amount: '10.00', method: 'cash', occurred_at: '2026-11-22T10:15:00.000000Z',
      recorded_by: 7, cash_attached: true,
    }],
  },
  duplicate: false,
  cash_attached: true,
}

beforeEach(async () => {
  fake.reset()
  clearSession()
  fake.reply('app_status', ready)
  await api.appStatus()
  setSession(SESSION, owner.user_id)
  vi.stubGlobal('localStorage', memoryStorage())
})

afterEach(() => {
  vi.unstubAllGlobals()
})

test('a sale is sent only after Rust has flushed its pending reference to a file', async () => {
  const order: string[] = []
  fake.reply('pending_operations_load', null)
  fake.reply('pending_operations_save', (args: Saved) => {
    order.push(args.request.input.value === null ? 'cleared' : 'saved')
    return null
  })
  fake.reply('sale_create', () => {
    order.push('sent')
    throw 'connection lost'
  })
  const recorder = createRecorder(owner, await openPendingFile(owner))

  const error = await recorder.run('sale_create', saleInput).catch((reason: unknown) => reason)

  expect(apiErrorCode(error)).toBe('outcome_unknown')
  // The outcome is unknown, so the reference stays on disk.
  expect(order).toEqual(['saved', 'sent'])
  expect(savedReferences()).toEqual([[REFERENCE]])
  expect(recorder.durability).toBe('persisted')
})

test('a confirmed sale is removed from the file again', async () => {
  fake.reply('pending_operations_load', null)
  fake.reply('pending_operations_save', null)
  fake.reply('sale_create', created)
  const recorder = createRecorder(owner, await openPendingFile(owner))

  expect(await recorder.run('sale_create', saleInput)).toEqual(created)

  await vi.waitFor(() => expect(savedReferences()).toEqual([[REFERENCE], null]))
})

test('a sale is never sent when Rust cannot flush its pending reference', async () => {
  fake.reply('pending_operations_load', null)
  fake.fail('pending_operations_save', { code: 'storage_full', message: 'Storage is full.' })
  fake.reply('sale_create', created)
  const recorder = createRecorder(owner, await openPendingFile(owner))

  await expect(recorder.run('sale_create', saleInput)).rejects.toSatisfy(
    (error: unknown) => apiErrorCode(error) === 'storage_error',
  )
  expect(fake.calls('sale_create')).toHaveLength(0)
  expect(await recorder.resolve()).toEqual([])
})

test('a sale is never sent when the saved list could not be read', async () => {
  fake.fail('pending_operations_load', { code: 'storage_error', message: 'Storage is unavailable.' })
  fake.reply('sale_create', created)
  const recorder = createRecorder(owner, await openPendingFile(owner))

  await expect(recorder.run('sale_create', saleInput)).rejects.toSatisfy(
    (error: unknown) => apiErrorCode(error) === 'storage_error',
  )
  expect(fake.calls('sale_create')).toHaveLength(0)
})

test('after a restart the list from the file is looked up', async () => {
  fake.reply('pending_operations_load', stored)
  fake.reply('pending_operations_save', null)
  fake.reply('operation_lookup', { state: 'absent' })
  const recorder = createRecorder(owner, await openPendingFile(owner))

  const [found] = await recorder.resolve()

  expect(found.state).toBe('absent')
  expect(fake.calls('operation_lookup')).toHaveLength(1)
})

test('requests an older version left in WebView storage move into the file', async () => {
  localStorage.setItem(pendingOperationsKey(owner), stored)
  fake.reply('pending_operations_load', null)
  fake.reply('pending_operations_save', null)
  fake.reply('operation_lookup', { state: 'absent' })

  const recorder = createRecorder(owner, await openPendingFile(owner))

  expect(savedValues()).toEqual([stored])
  expect(localStorage.getItem(pendingOperationsKey(owner))).toBeNull()
  expect((await recorder.resolve()).map(found => found.state)).toEqual(['absent'])
})
