import { expect, test } from 'vitest'
import type { Product, Variant } from '../api/client.ts'
import type { CartLine } from '../utils/checkout.ts'
import { nextCartLines } from './CartProvider.tsx'

function makeItem(id: number, name: string, price: string): { product: Product; variant: Variant } {
  const variant = {
    id,
    product: id,
    name: 'Regular',
    price,
    is_active: true,
    sort_order: 0,
  } as Variant
  const product = {
    id,
    name,
    category: '',
    price,
    is_active: true,
    variants: [variant],
  } as Product
  return { product, variant }
}

function makeLine(id: number, name: string, price: string, quantity: number): CartLine {
  return {
    variant: id,
    quantity,
    expected_unit_price: price,
    product: id,
    product_name: name,
    variant_name: 'Regular',
  }
}

test('setQty above the money limit leaves the cart unchanged and raises tooLarge', () => {
  const initial = [makeLine(1, 'Gold', '9999999999.99', 1)]

  const overLimit = nextCartLines(initial, { kind: 'qty', variant: 1, quantity: 2 })
  expect(overLimit).toEqual({ lines: initial, tooLarge: true, accepted: false })

  const unsafeInt = nextCartLines(initial, { kind: 'qty', variant: 1, quantity: 100_000 })
  expect(unsafeInt).toEqual({ lines: initial, tooLarge: true, accepted: false })
})

test('adding a second line that pushes the cart total above the limit is refused', () => {
  const first = makeLine(1, 'First', '9999999999.99', 1)
  const second = makeItem(2, 'Second', '0.01')

  const result = nextCartLines([first], {
    kind: 'add',
    product: second.product,
    variant: second.variant,
    quantity: 1,
  })

  expect(result).toEqual({ lines: [first], tooLarge: true, accepted: false })
})

test('a normal change after a refusal succeeds and clears tooLarge', () => {
  const first = makeItem(1, 'First', '5000000000.00')
  const second = makeItem(2, 'Second', '10.00')
  const initial = [makeLine(1, 'First', first.variant.price, 1)]

  const refused = nextCartLines(initial, { kind: 'qty', variant: 1, quantity: 3 })
  expect(refused.tooLarge).toBe(true)
  expect(refused.accepted).toBe(false)

  const recovered = nextCartLines(refused.lines, {
    kind: 'add',
    product: second.product,
    variant: second.variant,
    quantity: 1,
  })
  expect(recovered.tooLarge).toBe(false)
  expect(recovered.accepted).toBe(true)
  expect(recovered.lines).toHaveLength(2)

  const cleared = nextCartLines(refused.lines, { kind: 'clear' })
  expect(cleared).toEqual({ lines: [], tooLarge: false, accepted: true })
})
