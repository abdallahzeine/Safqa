import type { CommandInput, SaleCreated, Variant } from '../api/contracts.ts'
import type { ShopSettings } from '../settings/shopSettings.ts'
import { lineTotal, sumCents } from './money.ts'
import type { CartDraftInput } from './cartPersistence.ts'
import type { SalePayment } from './payInput.ts'

/**
 * One line of the cart, as saved by `createCartPersistence`. `unavailable` is
 * set by `applyPriceChanges` or `markUnavailable` for a size the shop cannot sell.
 */
export type CartLine = CartDraftInput['lines'][number] & { unavailable?: boolean }

/**
 * What the cashier has typed in the checkout dialog. `received` is the cash for the full-cash choice and
 * `partReceived` the cash for Part now + Cash; each is '' when nothing is typed, and neither fills the other.
 */
export type CheckoutDraft = CartDraftInput['checkout'] & { received: string; partReceived: string }

export type SaleInput = CommandInput<'sale_create'>

export type CheckoutStatus = 'paid' | 'partial' | 'debt' | 'overpaid'

export interface CheckoutResult {
  sale: SaleCreated['sale']
  shouldPrint: boolean
  note: 'outside_shift' | null
}

/** The cart total in cents. */
export function cartTotal(lines: readonly CartLine[]): number {
  return sumCents(lines.map(line => lineTotal(line.expected_unit_price, line.quantity)))
}

/** Compares what is paid with the total. A zero total with nothing paid counts as paid. */
export function checkoutStatus(totalCents: number, paidCents: number): CheckoutStatus {
  if (paidCents > totalCents) return 'overpaid'
  if (paidCents === totalCents) return 'paid'
  if (paidCents === 0) return 'debt'
  return 'partial'
}

/**
 * The exact `sale_create` input, with the validated payment from `payInput`. The lines keep the
 * cart's order, the order the cashier rang them up: Rust saves, shows and prints them in it.
 */
export function buildSaleInput(
  lines: readonly CartLine[],
  payment: SalePayment,
  reference: string,
): SaleInput {
  return {
    client_reference: reference,
    lines: lines.map(line => ({
      variant: line.variant,
      quantity: line.quantity,
      expected_unit_price: line.expected_unit_price,
    })),
    ...payment,
  }
}

/**
 * After a `price_changed` error: every line whose variant is in the error's
 * list gets the new price. A variant that is switched off marks its line unavailable.
 */
export function applyPriceChanges(
  lines: readonly CartLine[],
  variants: readonly Variant[],
): CartLine[] {
  return lines.map(line => {
    const changed = variants.find(variant => variant.id === line.variant)
    if (changed === undefined) return line

    const updated: CartLine = { ...line, expected_unit_price: changed.price }
    if (!changed.is_active) updated.unavailable = true
    return updated
  })
}

/**
 * After a `not_sellable` error: marks every line whose variant id is in `ids`
 * as unavailable and leaves the other lines untouched.
 */
export function markUnavailable(
  lines: readonly CartLine[],
  ids: readonly number[],
): CartLine[] {
  const missing = new Set(ids)
  return lines.map(line => (missing.has(line.variant) ? { ...line, unavailable: true } : line))
}

/** What the screen shows and does after a sale is saved or recovered by lookup. */
export function checkoutResult(
  reply: SaleCreated,
  settings: Pick<ShopSettings, 'autoPrint'>,
  fromLookup: boolean,
): CheckoutResult {
  return {
    sale: reply.sale,
    shouldPrint: settings.autoPrint && !reply.duplicate && !fromLookup,
    note: reply.cash_attached === false ? 'outside_shift' : null,
  }
}
