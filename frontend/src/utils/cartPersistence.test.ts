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

test('the same cashier gets the cart lines and typed cash back', () => {
  const storage = memoryStorage()
  const draft: CartDraftInput = { ...twoLines, checkout: { ...twoLines.checkout, received: '5000' } }
  expect(createCartPersistence(ownerA, () => storage).save(draft)).toEqual({ kind: 'saved' })

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') {
    expect(loaded.draft.lines.map(l => l.variant)).toEqual([3, 7])
    expect(loaded.draft.checkout.received).toBe('5000')
  }
})

test('a cart saved before the typed cash was kept still loads, with nothing typed', () => {
  const storage = memoryStorage()
  createCartPersistence(ownerA, () => storage).save(twoLines)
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

test('the cash typed for a part payment is kept apart from the full-cash value and comes back with the cart', () => {
  const storage = memoryStorage()
  const draft: CartDraftInput = {
    ...twoLines,
    checkout: { ...twoLines.checkout, received: '5000', partReceived: '120.50' },
  }
  expect(createCartPersistence(ownerA, () => storage).save(draft)).toEqual({ kind: 'saved' })

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') {
    expect(loaded.draft.checkout.received).toBe('5000')
    expect(loaded.draft.checkout.partReceived).toBe('120.50')
  }
})

test('a cart saved before the part payment cash was kept still loads, with nothing typed there', () => {
  const storage = memoryStorage()
  createCartPersistence(ownerA, () => storage).save({
    ...twoLines,
    checkout: { ...twoLines.checkout, received: '5000', partReceived: '9' },
  })
  const key = storage.key(0)!
  const old = JSON.parse(storage.getItem(key)!)
  delete old.checkout.partReceived
  storage.setItem(key, JSON.stringify(old))

  const loaded = createCartPersistence(ownerA, () => storage).load()

  expect(loaded.kind).toBe('loaded')
  if (loaded.kind === 'loaded') {
    expect(loaded.draft.checkout.received).toBe('5000')
    expect(loaded.draft.checkout.partReceived).toBe('')
  }
})

function seedRawCart(storage: ReturnType<typeof memoryStorage>, lines: CartDraftInput['lines']) {
  const key = `safqa.cart.v2:${EPOCH}:${ownerA.user_id}`
  storage.setItem(key, JSON.stringify({ owner: ownerA, lines, checkout: twoLines.checkout }))
  return key
}

test('a saved cart with a line total above the limit or unsafe integer is discarded as invalid', () => {
  for (const [price, quantity] of [
    ['9999999999.99', 2],
    ['9999999999.99', 100_000],
  ] as const) {
    const storage = memoryStorage()
    const key = seedRawCart(storage, [
      {
        variant: 1,
        quantity,
        expected_unit_price: price,
        product: 1,
        product_name: 'Gold',
        variant_name: 'Bar',
      },
    ])

    expect(createCartPersistence(ownerA, () => storage).load()).toEqual({ kind: 'missing' })
    expect(storage.getItem(key)).toBeNull()
  }
})

test('a saved cart whose combined total exceeds the limit uses the invalid-record path', () => {
  const overTotalLines: CartDraftInput['lines'] = [
    {
      variant: 1,
      quantity: 1,
      expected_unit_price: '5000000000.00',
      product: 1,
      product_name: 'A',
      variant_name: 'One',
    },
    {
      variant: 2,
      quantity: 1,
      expected_unit_price: '5000000000.00',
      product: 2,
      product_name: 'B',
      variant_name: 'One',
    },
  ]

  const removableStorage = memoryStorage()
  const key = seedRawCart(removableStorage, overTotalLines)
  expect(createCartPersistence(ownerA, () => removableStorage).load()).toEqual({ kind: 'missing' })
  expect(removableStorage.getItem(key)).toBeNull()

  const lockedStorage = memoryStorage()
  seedRawCart(lockedStorage, overTotalLines)
  const unremovable = {
    getItem: (k: string) => lockedStorage.getItem(k),
    setItem: (k: string, v: string) => lockedStorage.setItem(k, v),
    removeItem: () => {
      throw new Error('blocked')
    },
  }
  expect(createCartPersistence(ownerA, () => unremovable).load()).toEqual({ kind: 'invalid-record' })
})

test('a saved cart whose combined total equals the limit still loads', () => {
  const storage = memoryStorage()
  seedRawCart(storage, [
    {
      variant: 1,
      quantity: 1,
      expected_unit_price: '5000000000.00',
      product: 1,
      product_name: 'A',
      variant_name: 'One',
    },
    {
      variant: 2,
      quantity: 1,
      expected_unit_price: '4999999999.99',
      product: 2,
      product_name: 'B',
      variant_name: 'One',
    },
  ])

  const loaded = createCartPersistence(ownerA, () => storage).load()
  expect(loaded.kind).toBe('loaded')
})
