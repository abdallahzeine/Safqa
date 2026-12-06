import type { CommandInput, Product } from '../api/contracts.ts'
import { formatWire, parseMoney } from './money.ts'
import { priceProblem, type PriceProblem } from './priceProblem.ts'

/** One size in the product form. `id` is null until the size has been saved. */
export interface VariantForm {
  id: number | null
  name: string
  /** What the owner types, such as "2.5". */
  price: string
  is_active: boolean
}

export interface ProductForm {
  id: number | null
  name: string
  category: string
  is_active: boolean
  variants: VariantForm[]
}

export type ProductSaveInput = CommandInput<'product_save'>

/** The texts a form error can point at: each is a key of the `productForm` texts. */
export type ProductFormErrorKey = 'required' | 'need_one' | 'need_active' | `price_${PriceProblem}`

/** Field to message key, for example `{ name: 'required', 'variants.1.price': 'price_too_big' }`. */
export type ProductFormErrors = Record<string, ProductFormErrorKey>

export type ProductSaveResult =
  | { ok: true; input: ProductSaveInput }
  | { ok: false; errors: ProductFormErrors }

/** A `products_list` item as an editable form. */
export function formFromProduct(product: Product): ProductForm {
  return {
    id: product.id,
    name: product.name,
    category: product.category,
    is_active: product.is_active,
    variants: product.variants.map(variant => ({
      id: variant.id,
      name: variant.name,
      price: variant.price,
      is_active: variant.is_active,
    })),
  }
}

/** The exact `product_save` input, or what is wrong with the form. */
export function buildProductSave(form: ProductForm): ProductSaveResult {
  const errors: ProductFormErrors = {}
  const variants: ProductSaveInput['variants'] = []

  if (form.name.trim() === '') errors.name = 'required'

  form.variants.forEach((variant, index) => {
    const name = variant.name.trim()
    const cents = parseMoney(variant.price)
    const problem = priceProblem(variant.price)
    if (name === '') errors[`variants.${index}.name`] = 'required'
    // `priceProblem` is null only for a price `parseMoney` accepts, so the fallback never shows.
    if (problem !== null || cents === null) {
      errors[`variants.${index}.price`] = `price_${problem ?? 'not_number'}`
      return
    }
    variants.push({ id: variant.id, name, price: formatWire(cents), is_active: variant.is_active })
  })

  if (form.variants.length === 0) {
    errors.variants = 'need_one'
  } else if (form.is_active && !form.variants.some(variant => variant.is_active)) {
    errors.variants = 'need_active'
  }

  if (Object.keys(errors).length > 0) return { ok: false, errors }
  return {
    ok: true,
    input: {
      id: form.id,
      name: form.name.trim(),
      category: form.category.trim(),
      is_active: form.is_active,
      variants,
    },
  }
}

/**
 * After the owner agreed to switch off sold sizes: keep every unsaved edit, and
 * make each protected size inactive. A size the form had dropped is added back
 * at the end from the reloaded product.
 */
export function mergeProtected(
  form: ProductForm,
  reloaded: Product,
  ids: readonly number[],
): ProductForm {
  const variants = form.variants.map(variant =>
    variant.id !== null && ids.includes(variant.id) ? { ...variant, is_active: false } : variant,
  )

  for (const id of ids) {
    if (variants.some(variant => variant.id === id)) continue
    const original = reloaded.variants.find(variant => variant.id === id)
    if (original === undefined) continue
    variants.push({ id, name: original.name, price: original.price, is_active: false })
  }

  return { ...form, variants }
}
