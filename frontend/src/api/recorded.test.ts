import { beforeEach, expect, test, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
import { fake } from '../test/fakeInvoke'
import { fileStorage, storageFile } from '../test/fileStorage'
import { memoryStorage } from '../test/memoryStorage'
import { api, apiErrorCode, clearSession, setSession } from './client'
import { appStatusSchema, commandSchemas, idSchema } from './contracts'
import { createRecorder } from './recorded'
import { runWithRecovery } from './runWithRecovery'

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

// A sale for 10.00, paid in cash: the same one in the request and in every reply.
const saleInput = {
  client_reference: REFERENCE,
  lines: [{ variant: 3, quantity: 1, expected_unit_price: '10.00' }],
  method: 'cash' as const,
  amount_paid: '10.00',
}

// The sale's reference, typed the way the recorder wants it.
function idempotencyKey() {
  return commandSchemas.sale_create.input.parse(saleInput).client_reference
}

function savedSale() {
  return {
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
      id: 80,
      sale: 41,
      product: 5,
      product_name: 'Tea',
      variant: 3,
      variant_name: 'Large',
      unit_price: '10.00',
      quantity: 1,
      line_total: '10.00',
    }],
    returns: [],
    payments: [{
      id: 90,
      sale: 41,
      amount: '10.00',
      method: 'cash',
      occurred_at: '2026-11-22T10:15:00.000000Z',
      recorded_by: 7,
      cash_attached: true,
    }],
  }
}

// What the lookup sends to ask about the stored sale.
const lookupCall = {
  request: {
    session_id: SESSION,
    input: { client_reference: REFERENCE, command: 'sale_create', request: saleInput },
  },
}

const created = { sale: savedSale(), duplicate: false, cash_attached: true }
const foundAgain = { sale: savedSale(), duplicate: true, cash_attached: true }
const priceChanged = {
  code: 'price_changed',
  message: 'Sale prices have changed.',
  details: {
    variants: [{ id: 3, product: 5, name: 'Large', price: '12.00', is_active: true, sort_order: 0 }],
  },
}

// Every request reference found in whatever the recorder wrote to the storage.
function storedReferences(storage: Storage): string[] {
  const found: string[] = []
  for (let i = 0; i < storage.length; i++) {
    const raw = storage.getItem(storage.key(i)!)
    const saved = JSON.parse(raw!) as { operations: { input: { client_reference: string } }[] }
    for (const operation of saved.operations) found.push(operation.input.client_reference)
  }
  return found
}

beforeEach(async () => {
  fake.reset()
  clearSession()
  fake.reply('app_status', ready)
  await api.appStatus()
  setSession(SESSION, owner.user_id)
})

test('run returns the saved sale, and nothing is left to resolve', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.reply('sale_create', created)

  const result = await recorder.run('sale_create', saleInput)

  expect(result).toEqual(created)
  expect(await recorder.resolve()).toEqual([])
})

test('the request is already in storage while invoke is still waiting', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  let reply: (value: unknown) => void = () => {}
  fake.reply('sale_create', () => new Promise(resolve => { reply = resolve }))

  const running = recorder.run('sale_create', saleInput)
  await vi.waitFor(() => expect(fake.calls('sale_create')).toHaveLength(1))

  expect(storedReferences(storage)).toEqual([REFERENCE])

  reply(created)
  await running
  expect(storedReferences(storage)).toEqual([])
})

test('a backend rejection is rethrown and nothing stays stored', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.fail('sale_create', priceChanged)

  const error = await recorder.run('sale_create', saleInput).then(() => null, (reason: unknown) => reason)

  expect(apiErrorCode(error)).toBe('price_changed')
  expect(error).toMatchObject({
    failure: { kind: 'backend', error: { details: { variants: [{ id: 3, price: '12.00' }] } } },
  })
  expect(storedReferences(storage)).toEqual([])
})

test('a lost reply throws outcome_unknown and the request stays stored', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')

  const error = await recorder.run('sale_create', saleInput).then(() => null, (reason: unknown) => reason)

  expect(apiErrorCode(error)).toBe('outcome_unknown')
  expect(storedReferences(storage)).toEqual([REFERENCE])
})

test('checkout recovers an unreadable sale reply when lookup locates the exact reference', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.reply('sale_create', { ...created, sale: { ...created.sale, total: '10.0' } })
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })
  const checking = vi.fn()

  await expect(runWithRecovery(recorder, 'sale_create', saleInput, checking))
    .resolves.toEqual({ state: 'recovered' })
  expect(checking).toHaveBeenCalledTimes(1)
  expect(fake.calls('operation_lookup')).toEqual([lookupCall])
  expect(storedReferences(storage)).toEqual([])
})

test('a lookup that finds another request under the reference is a conflict, never recovered', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  fake.reply('operation_lookup', { state: 'mismatch' })

  const result = await runWithRecovery(recorder, 'sale_create', saleInput)

  expect(result.state).toBe('conflict')
  expect(result.state === 'conflict' && apiErrorCode(result.error)).toBe('reference_conflict')
  expect(storedReferences(storage)).toEqual([REFERENCE])
  expect(await recorder.resolve()).toEqual([{
    state: 'mismatch', operation: { command: 'sale_create', input: saleInput },
  }])
  expect(storedReferences(storage)).toEqual([REFERENCE])
})

test('a committed reply for another command is a conflict and the request stays stored', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('debt_create')
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })

  const result = await runWithRecovery(recorder, 'debt_create', {
    client_reference: REFERENCE, customer_name: 'Ahmad', original_amount: '10.00',
  })

  expect(result.state).toBe('conflict')
  expect(storedReferences(storage)).toEqual([REFERENCE])
})

test('a request that is no longer stored and that the lookup does not know is not saved', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  fake.reply('operation_lookup', { state: 'absent' })

  // Discarded before the lookup read the stored requests.
  const result = await runWithRecovery(recorder, 'sale_create', saleInput, () => {
    recorder.discard(idempotencyKey())
  })

  expect(result).toMatchObject({ state: 'pending', error: { failure: { kind: 'outcome_unknown' } } })
})

test('a request the banner already found saved is still recovered', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  recorder.onUnsettled(() => void recorder.resolve())
  fake.lose('sale_create')
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })

  await expect(runWithRecovery(recorder, 'sale_create', saleInput))
    .resolves.toEqual({ state: 'recovered' })
  expect(storedReferences(storage)).toEqual([])
})

test('checkout keeps the exact sale pending when its reply is lost and lookup reports absent', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  fake.reply('operation_lookup', { state: 'absent' })

  const result = await runWithRecovery(recorder, 'sale_create', saleInput)
  expect(result).toMatchObject({ state: 'pending', error: { failure: { kind: 'outcome_unknown' } } })
  expect(storedReferences(storage)).toEqual([REFERENCE])
  expect(await createRecorder(owner, storage).resolve()).toEqual([{
    state: 'absent', operation: { command: 'sale_create', input: saleInput },
  }])
})

// The replies here are written by the test: this checks what is sent and that the replies pass
// validation. The shop's own behaviour is checked in src-tauri/tests (history.rs, drawer.rs).
test('client contract: history cancellation and the day report send the order and the date', async () => {
  const sale = savedSale()
  const cancelled = { ...sale, is_cancelled: true }
  const report = {
    period_label: 'custom',
    from_date: '2026-11-21T21:00:00.000000Z',
    // The last microsecond of 22 November in Damascus (Rust's inclusive end, time.rs).
    to_date: '2026-11-22T20:59:59.999999Z',
    summary: {
      total_sales: '0.00', order_count: 0, average_order: '0.00', total_items_sold: 0,
      total_paid: '0.00', total_remaining: '0.00',
    },
    cancelled: { count: 1, total: '10.00' },
    returns: { count: 1, total: '10.00', debt_reduced: '0.00', cash: '10.00', card: '0.00', other: '0.00' },
    net_sales: '-10.00',
    best_sellers: [{ product_id: 5, product_name: 'Tea', variant_id: 3, variant_name: 'Large', quantity_sold: -1, revenue: '-10.00' }],
    split: { cash: '0.00', card: '0.00', other: '0.00', pay_later: '0.00' },
    by_status: {},
    collections: { debt_payments: '0.00', sale_payments: '0.00', total: '0.00' },
    manual_debts: { count: 0, total: '0.00' },
  }
  const date = { from_date: '2026-11-22', to_date: '2026-11-22' }
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })
  fake.reply('sales_list', [sale])
  const cancelInput = { id: 41, reason: 'Wrong size', client_reference: REFERENCE }
  const cancelResult = { sale: cancelled, return_entry: null, duplicate: true }
  fake.reply('sale_cancel', cancelResult)
  fake.reply('sales_report', report)

  await expect(api.operationLookup('sale_create', saleInput)).resolves.toEqual({
    state: 'committed', command: 'sale_create', result: foundAgain,
  })
  await expect(api.allSales({ ...date, search: '12' })).resolves.toEqual([sale])
  expect(fake.calls('sales_list')).toEqual([{
    request: { session_id: SESSION, input: { ...date, search: '12' } },
  }])
  await expect(createRecorder(owner, memoryStorage()).run('sale_cancel', cancelInput)).resolves.toEqual(cancelResult)
  expect(fake.calls('sale_cancel')).toEqual([{ request: { session_id: SESSION, input: cancelInput } }])
  await expect(api.getSalesReport(date)).resolves.toEqual(report)
  expect(fake.calls('sales_report')).toEqual([{ request: { session_id: SESSION, input: date } }])
})

test('recorder: a stored request that the lookup finds committed is returned and removed', async () => {
  const storage = memoryStorage()
  fake.lose('sale_create')
  await createRecorder(owner, storage).run('sale_create', saleInput).catch(() => undefined)
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })

  // A second recorder reading the same storage.
  const reopened = createRecorder(owner, storage)
  const resolved = await reopened.resolve()

  expect(resolved).toEqual([{ state: 'committed', command: 'sale_create', result: foundAgain }])
  expect(fake.calls('operation_lookup')).toEqual([lookupCall])
  expect(storedReferences(storage)).toEqual([])
})

test('a stored request that the lookup does not find stays stored', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  await recorder.run('sale_create', saleInput).catch(() => undefined)
  fake.reply('operation_lookup', { state: 'absent' })

  const resolved = await recorder.resolve()

  expect(resolved).toEqual([{ state: 'absent', operation: { command: 'sale_create', input: saleInput } }])
  expect(storedReferences(storage)).toEqual([REFERENCE])
})

test('retrySame sends the same input and the same reference again', async () => {
  const storage = memoryStorage()
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  await recorder.run('sale_create', saleInput).catch(() => undefined)
  fake.reply('operation_lookup', { state: 'absent' })
  const [pending] = await recorder.resolve()
  if (pending?.state !== 'absent') throw new Error('the request should still be pending')

  fake.reply('sale_create', foundAgain)
  const result = await recorder.retrySame(pending.operation)

  const [firstTry, secondTry] = fake.calls('sale_create')
  expect(secondTry).toEqual(firstTry)
  expect(secondTry).toEqual({ request: { session_id: SESSION, input: saleInput } })
  expect(result).toEqual(foundAgain)
  expect(storedReferences(storage)).toEqual([])
})

// The app gives the recorder `() => localStorage`. Here that is a storage kept in a file, and
// every "app run" gets a new storage object and a new recorder: only the file carries over.
function openApp(file: string, who: typeof owner = owner) {
  vi.stubGlobal('localStorage', fileStorage(file))
  return createRecorder(who, () => localStorage)
}

test('a checkout left pending survives closing the app and is recovered exactly once', async () => {
  const disk = storageFile()
  try {
    fake.lose('sale_create')
    const error = await openApp(disk.file).run('sale_create', saleInput).catch((reason: unknown) => reason)
    expect(apiErrorCode(error)).toBe('outcome_unknown')
    expect(storedReferences(fileStorage(disk.file))).toEqual([REFERENCE])

    const committed = { state: 'committed', command: 'sale_create', result: foundAgain }
    fake.reply('operation_lookup', committed)
    const second = openApp(disk.file)
    expect(second.durability).toBe('persisted')
    expect(await second.resolve()).toEqual([committed])
    expect(await second.resolve()).toEqual([])
    expect(await openApp(disk.file).resolve()).toEqual([])

    expect(fake.calls('operation_lookup')).toEqual([lookupCall])
    expect(fake.calls('sale_create')).toHaveLength(1)
    expect(storedReferences(fileStorage(disk.file))).toEqual([])
  } finally {
    vi.unstubAllGlobals()
    disk.remove()
  }
})

// Restoring a backup gives the shop a new data set id (backup.rs checks that Rust does).
test('after an older shop is restored, the pending checkout of the newer data is not looked up or sent', async () => {
  const disk = storageFile()
  try {
    fake.lose('sale_create')
    await openApp(disk.file).run('sale_create', saleInput).catch(() => undefined)

    const restored = appStatusSchema.parse({
      ...ready,
      dataset_epoch: '9a4c7d2e-1b6f-4a83-8c15-6e0d3f9b2a71',
    })
    if (restored.state !== 'ready') throw new Error('the fixture must be a ready status')
    fake.reply('restore_apply', restored)
    await api.restoreApply({ candidate_id: REFERENCE })
    const after = openApp(disk.file, { ...owner, dataset_epoch: restored.dataset_epoch })

    expect(await after.resolve()).toEqual([])
    expect(fake.calls('operation_lookup')).toEqual([])
    expect(fake.calls('sale_create')).toHaveLength(1)
    // Still on disk under the newer data's own key; nothing was thrown away.
    expect(storedReferences(fileStorage(disk.file))).toEqual([REFERENCE])
  } finally {
    vi.unstubAllGlobals()
    disk.remove()
  }
})


test('a recorder refuses writes and lookups after the session owner changes', async () => {
  const storage = memoryStorage()
  const write = vi.spyOn(storage, 'setItem')
  const remove = vi.spyOn(storage, 'removeItem')
  const recorder = createRecorder(owner, storage)
  fake.lose('sale_create')
  await expect(recorder.run('sale_create', saleInput)).rejects.toBeDefined()
  const callsBefore = fake.calls('sale_create').length
  write.mockClear()
  remove.mockClear()

  clearSession()
  setSession('ac0b8e1c-24d8-4b4e-8148-20e1120f9c3c', idSchema.parse(8))
  fake.reply('sale_create', created)
  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })
  await expect(recorder.run('sale_create', saleInput)).rejects.toThrow(/stale recorder/i)
  await expect(recorder.resolve()).rejects.toThrow(/stale recorder/i)
  expect(fake.calls('sale_create')).toHaveLength(callsBefore)
  expect(fake.calls('operation_lookup')).toEqual([])
  expect(write).not.toHaveBeenCalled()
  expect(remove).not.toHaveBeenCalled()
  expect(storedReferences(storage)).toEqual([REFERENCE])
})

test('a recorder refuses a write after a dataset switch with the same session', async () => {
  const storage = memoryStorage()
  const write = vi.spyOn(storage, 'setItem')
  const recorder = createRecorder(owner, storage)
  fake.reply('restore_apply', { ...ready, dataset_epoch: '9a4c7d2e-1b6f-4a83-8c15-6e0d3f9b2a71' })
  await api.restoreApply({ candidate_id: REFERENCE })

  fake.reply('sale_create', created)
  await expect(recorder.run('sale_create', saleInput)).rejects.toThrow(/stale recorder/i)
  expect(fake.calls('sale_create')).toEqual([])
  expect(write).not.toHaveBeenCalled()
  expect(storage.length).toBe(0)
})

test('a sale is never sent if its pending reference cannot be kept on disk', async () => {
  const recorder = createRecorder(owner, () => undefined)
  fake.reply('sale_create', created)

  await expect(recorder.run('sale_create', saleInput)).rejects.toSatisfy(
    (error: unknown) => apiErrorCode(error) === 'storage_error',
  )
  expect(fake.calls('sale_create')).toHaveLength(0)
})
