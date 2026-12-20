import { expect, test } from 'vitest'
import { parseCommandOutput } from '../api/contracts.ts'
import { buildProductSave, formFromProduct, mergeProtected } from './productForm.ts'
import type { ProductForm } from './productForm.ts'

// Tea as Rust sends it after the shop hid the sold size 5.
const reloaded = parseCommandOutput('products_list', [
  {
    id: 1,
    name: 'Tea',
    category: 'Drinks',
    price: '2.00',
    is_active: true,
    created_at: '2026-11-22T10:00:00.000000Z',
    updated_at: '2026-11-22T10:00:00.000000Z',
    variants: [
      { id: 5, product: 1, name: 'Small', price: '1.00', is_active: false, sort_order: 0 },
      { id: 6, product: 1, name: 'Large', price: '2.00', is_active: true, sort_order: 1 },
    ],
  },
])[0]

test('mergeProtected keeps every unsaved edit and puts the protected size back switched off', () => {
  // The owner renamed Tea and removed size 5, which has been sold.
  const form: ProductForm = {
    id: 1,
    name: 'Tea2',
    category: 'Drinks',
    is_active: true,
    variants: [{ id: 6, name: 'Large', price: '2.00', is_active: true }],
  }

  const merged = mergeProtected(form, reloaded, [5])

  expect(merged.name).toBe('Tea2')
  expect(merged.variants).toEqual([
    { id: 6, name: 'Large', price: '2.00', is_active: true },
    { id: 5, name: 'Small', price: '1.00', is_active: false },
  ])
})

test('saving an edited product preserves its size IDs and normalizes whole-cent prices', () => {
  const form = formFromProduct(reloaded)
  expect(form).toEqual({
    id: 1, name: 'Tea', category: 'Drinks', is_active: true,
    variants: [
      { id: 5, name: 'Small', price: '1.00', is_active: false },
      { id: 6, name: 'Large', price: '2.00', is_active: true },
    ],
  })
  expect(buildProductSave({
    ...form, name: '  شاي بالنعناع  ', category: ' مشروبات ',
    variants: [form.variants[0], { ...form.variants[1], price: '2.5' }],
  })).toEqual({
    ok: true,
    input: {
      id: 1, name: 'شاي بالنعناع', category: 'مشروبات', is_active: true,
      variants: [
        { id: 5, name: 'Small', price: '1.00', is_active: false },
        { id: 6, name: 'Large', price: '2.50', is_active: true },
      ],
    },
  })
})

/** The error key a typed price gets on a form, or null when the form saves. */
function priceError(price: string) {
  const result = buildProductSave({
    id: null,
    name: 'Tea',
    category: '',
    is_active: true,
    variants: [{ id: null, name: 'Small', price, is_active: true }],
  })
  return result.ok ? null : result.errors['variants.0.price'] ?? null
}

test('validates required, numeric, decimal precision, positivity, and maximum price', () => {
  expect(priceError('')).toBe('price_required')
  expect(priceError('abc')).toBe('price_not_number')
  expect(priceError('\u200F')).toBe('price_not_number')
  expect(priceError('1.234')).toBe('price_too_many_decimals')
  expect(priceError('٢٥٫٥٥٥')).toBe('price_too_many_decimals')
  expect(priceError('0')).toBe('price_not_positive')
  expect(priceError('٠')).toBe('price_not_positive')
  expect(priceError('-1')).toBe('price_not_positive')
  expect(priceError('-٥')).toBe('price_not_positive')
  expect(priceError('99999999999')).toBe('price_too_big')
  expect(priceError('٩٩٩٩٩٩٩٩٩٩٩')).toBe('price_too_big')
  expect(priceError('1,5')).toBe('price_not_number')
  expect(priceError('7500.50')).toBeNull()
  expect(priceError('٧٥٠٠٫٥٠')).toBeNull()
  expect(priceError('١٬٢٣٤٫٥٠')).toBeNull()
})

test('turning a hidden size back on or an active size off preserves is_active in the save input', () => {
  const form = formFromProduct(reloaded)
  const toggled = buildProductSave({
    ...form,
    variants: [
      { ...form.variants[0], is_active: true },
      { ...form.variants[1], is_active: false },
    ],
  })
  expect(toggled).toEqual({
    ok: true,
    input: {
      id: 1,
      name: 'Tea',
      category: 'Drinks',
      is_active: true,
      variants: [
        { id: 5, name: 'Small', price: '1.00', is_active: true },
        { id: 6, name: 'Large', price: '2.00', is_active: false },
      ],
    },
  })
})
