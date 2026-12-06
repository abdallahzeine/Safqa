import { expect, test } from 'vitest'
import { appStatusSchema, idSchema } from '../api/contracts'
import { brokenStorage, memoryStorage } from '../test/memoryStorage'
import { createPendingOperations, pendingOperationLookupInput, type PendingOperationRequest } from './pendingOperations'

const epoch = appStatusSchema.options[1].shape.dataset_epoch.parse('3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80')
const cashier = { dataset_epoch: epoch, user_id: idSchema.parse(14) }
const owner = { ...cashier, user_id: idSchema.parse(1) }
const reference = '72ab26fb-1521-4bc0-9af3-bc718b14fe99'
const payment = {
  command: 'debt_payment_create',
  input: { client_reference: reference, debt: 8, amount: '12.35', method: 'cash' },
} satisfies PendingOperationRequest

test('only the original cashier can recover the exact pending debt payment after reload', () => {
  const storage = memoryStorage()
  const before = createPendingOperations(cashier, () => storage)
  expect(before.loadStatus).toBe('ready')
  expect(before.retain(payment)).toEqual({ status: 'retained', operation: payment, durability: 'persisted' })
  expect(createPendingOperations(owner, () => storage).list()).toEqual([])

  const after = createPendingOperations(cashier, () => storage)
  expect(after.list()).toEqual([payment])
  const original = after.list()[0]
  expect(pendingOperationLookupInput(original))
    .toEqual({ client_reference: reference, command: 'debt_payment_create', request: payment.input })
  expect(after.retain({ ...payment, input: { ...payment.input, amount: '12.36' } }))
    .toEqual({ status: 'reference-conflict', existing: payment })
  expect(after.removeResolved(original.input.client_reference)).toBe('removed')
  expect(after.removeResolved(original.input.client_reference)).toBe('missing')
  expect(createPendingOperations(cashier, () => storage).list()).toEqual([])
})

test('a full storage quota keeps the payment available in the current cashier session only', () => {
  const storage = brokenStorage()
  const before = createPendingOperations(cashier, () => storage)
  const retained = before.retain(payment)
  expect(retained).toEqual({ status: 'retained', operation: payment, durability: 'memory-only' })
  expect(before.list()).toEqual([payment])
  expect(createPendingOperations(cashier, () => storage).list()).toEqual([])
  expect(before.removeResolved(before.list()[0].input.client_reference)).toBe('removed-from-memory')
})
