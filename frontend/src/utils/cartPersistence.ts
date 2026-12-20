import { z } from 'zod'
import { appStatusSchema, commandSchemas, idSchema } from '../api/contracts.ts'
import { cartTotalsWithinLimit } from './money.ts'

const ownerSchema = z.strictObject({
  dataset_epoch: appStatusSchema.options[1].shape.dataset_epoch,
  user_id: commandSchemas.auth_me.output.shape.user.shape.id,
})

const saleInput = commandSchemas.sale_create.input.shape
const cartLineSchema = saleInput.lines.element.extend({
  product: idSchema,
  product_name: z.string(),
  variant_name: z.string(),
  // Set by applyPriceChanges for a size the shop has switched off.
  unavailable: z.boolean().optional(),
})

const checkoutDraftSchema = z.strictObject({
  method: saleInput.method,
  checkoutOpen: z.boolean(),
  checkoutStatus: z.enum(['paid', 'partial', 'debt']),
  payAmount: z.string(),
  // The cash typed in the Pay panel. A cart saved before this was kept has none: that reads as "".
  received: z.string().default(''),
  // The cash typed for Part now + Cash, kept apart from `received`. Older saved carts have none.
  partReceived: z.string().default(''),
  customerName: z.string(),
  customerId: z.number().int().positive().optional(),
  clientReference: z.literal('').or(saleInput.client_reference),
  note: z.string(),
})

const cartDraftSchema = z.strictObject({
  lines: cartLineSchema
    .array()
    .refine(
      lines => new Set(lines.map(line => line.variant)).size === lines.length,
      { message: 'Use distinct variants.' },
    )
    .refine(cartTotalsWithinLimit, { message: 'Cart total is out of range.' }),
  checkout: checkoutDraftSchema,
})

const storedDraftSchema = cartDraftSchema.extend({ owner: ownerSchema })

export type CartDraftOwner = Readonly<z.output<typeof ownerSchema>>
export type CartDraft = z.output<typeof cartDraftSchema>
export type CartDraftInput = z.input<typeof cartDraftSchema>
export type CartDraftStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>

type ReadFailure = { kind: 'read-failed' } | { kind: 'invalid-record' }
type WriteFailure = { kind: 'write-failed' }

export type CartDraftLoadResult =
  | { kind: 'loaded'; draft: CartDraft }
  | { kind: 'missing' }
  | ReadFailure

export type CartDraftSaveResult =
  | { kind: 'saved' }
  | { kind: 'invalid-draft' }
  | ReadFailure
  | WriteFailure

export type CartDraftRemoveResult =
  | { kind: 'removed' }
  | { kind: 'missing' }
  | ReadFailure
  | WriteFailure

type ReadResult =
  | { kind: 'readable'; storage: CartDraftStorage; draft: CartDraft | null }
  | ReadFailure

export function createCartPersistence(
  scope: CartDraftOwner,
  getStorage: () => CartDraftStorage | undefined,
) {
  const owner = ownerSchema.parse(scope)
  const key = `safqa.cart.v2:${owner.dataset_epoch}:${owner.user_id}`

  function read(): ReadResult {
    let storage: CartDraftStorage | undefined
    let raw: string | null
    try {
      storage = getStorage()
      if (!storage) return { kind: 'read-failed' }
      raw = storage.getItem(key)
    } catch {
      return { kind: 'read-failed' }
    }

    if (raw === null) return { kind: 'readable', storage, draft: null }

    try {
      const payload: unknown = JSON.parse(raw)
      const saved = storedDraftSchema.safeParse(payload)
      if (saved.success && saved.data.owner.dataset_epoch === owner.dataset_epoch
        && saved.data.owner.user_id === owner.user_id) {
        const { lines, checkout } = saved.data
        return { kind: 'readable', storage, draft: { lines, checkout } }
      }
    } catch {
      return { kind: 'invalid-record' }
    }
    return { kind: 'invalid-record' }
  }

  // A saved cart that does not fit the schema (damaged, or from an older version) can never be
  // used, and `save` refuses to write over it. Remove it, so the cashier starts with an empty cart
  // that can be saved. If it cannot be removed, report the bad record as before.
  function discardInvalidRecord(invalid: ReadFailure): CartDraftLoadResult {
    try {
      getStorage()?.removeItem(key)
      return { kind: 'missing' }
    } catch {
      return invalid
    }
  }

  return {
    load(): CartDraftLoadResult {
      const existing = read()
      if (existing.kind === 'invalid-record') return discardInvalidRecord(existing)
      if (existing.kind !== 'readable') return existing
      return existing.draft === null ? { kind: 'missing' } : { kind: 'loaded', draft: existing.draft }
    },

    save(draft: CartDraftInput): CartDraftSaveResult {
      const validated = cartDraftSchema.safeParse(draft)
      if (!validated.success) return { kind: 'invalid-draft' }

      const existing = read()
      if (existing.kind !== 'readable') return existing
      try {
        existing.storage.setItem(key, JSON.stringify({ owner, ...validated.data }))
        return { kind: 'saved' }
      } catch {
        return { kind: 'write-failed' }
      }
    },

    remove(): CartDraftRemoveResult {
      const existing = read()
      if (existing.kind !== 'readable') return existing
      if (existing.draft === null) return { kind: 'missing' }

      try {
        existing.storage.removeItem(key)
        return { kind: 'removed' }
      } catch {
        return { kind: 'write-failed' }
      }
    },
  }
}
