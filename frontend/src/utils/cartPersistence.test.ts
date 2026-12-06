import { expect, test } from 'vitest'
import { memoryStorage } from '../test/memoryStorage.ts'
import { createCartPersistence } from './cartPersistence.ts'
import type { CartDraftInput, CartDraftOwner } from './cartPersistence.ts'

const EPOCH = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'
const REFERENCE = '9b1deb4d-3b7d-4bad-9bdd-2b0d7b3dcb6d'

// In the app these values come from `app_status` and `auth_me`, which brand them.
function owner(userId: number) {
  return { dataset_epoch: EPOCH, user_id: userId } as CartDraftOwner
}

const ownerA = owner(1)
const ownerB = owner(2)

const twoLines: CartDraftInput = {
  lines: [
    {
      variant: 3,
      quantity: 2,
      expected_unit_price: '1.50',
      product: 1,
      product_name: 'Tea',
      variant_name: 'Small',
    },
    {
      variant: 7,
      quantity: 1,
      expected_unit_price: '2.50',
      product: 2,
      product_name: 'Cake',
      variant_name: 'Slice',
    },
  ],
  checkout: {
    method: 'cash',
    checkoutOpen: false,
    checkoutStatus: 'paid',
    payAmount: '0.00',
    customerName: '',
    clientReference: REFERENCE,
    note: '',
  },
}

test('a cashier never sees another cashier\'s cart', () => {
  const storage = memoryStorage()
  expect(createCartPersistence(ownerA, () => storage).save(twoLines)).toEqual({ kind: 'saved' })

  expect(createCartPersistence(ownerB, () => storage).load()).toEqual({ kind: 'missing' })
})

test('the cash typed in the Pay panel comes back with the cart', () => {
  const storage = memoryStorage()
  const draft: CartDraftInput = { ...twoLines, checkout: { ...twoLines.checkout, received: '5000' } }
  expect(createCartPersistence(ownerA, () => storage).save(draft)).toEqual({ kind: 'saved' })

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') expect(loaded.draft.checkout.received).toBe('5000')
})

test('a cart saved before the typed cash was kept still loads, with nothing typed', () => {
  const storage = memoryStorage()
  createCartPersistence(ownerA, () => storage).save(twoLines)
  // Write it the way the older app did: the checkout part has no `received` at all.
  const key = storage.key(0)!
  const old = JSON.parse(storage.getItem(key)!)
  delete old.checkout.received
  storage.setItem(key, JSON.stringify(old))

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') {
    expect(loaded.draft.lines).toHaveLength(2)
    expect(loaded.draft.checkout.received).toBe('')
  }
})

test('the same cashier gets the cart back', () => {
  const storage = memoryStorage()
  createCartPersistence(ownerA, () => storage).save(twoLines)

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') {
    expect(loaded.draft.lines).toHaveLength(2)
    expect(loaded.draft.lines.map(l => l.variant)).toEqual([3, 7])
  }
})
