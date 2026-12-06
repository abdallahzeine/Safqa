import type { CommandInput, SaleCreated, Variant } from '../api/contracts.ts'
import type { ShopSettings } from '../settings/shopSettings.ts'
import { lineTotal, sumCents } from './money.ts'
import type { CartDraftInput } from './cartPersistence.ts'
import type { SalePayment } from './payInput.ts'

/**
 * One line of the cart, as saved by `createCartPersistence`. `unavailable` is
 * set by `applyPriceChanges` for a size the shop has switched off.
 */
export type CartLine = CartDraftInput['lines'][number] & { unavailable?: boolean }

/** What the cashier has typed in the checkout dialog (`received` is '' when nothing is typed). */
export type CheckoutDraft = CartDraftInput['checkout'] & { received: string }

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

/** The exact `sale_create` input, with the validated payment from `payInput`. */
export function buildSaleInput(
  lines: readonly CartLine[],
  payment: SalePayment,
  reference: string,
): SaleInput {
  return {
    client_reference: reference,
    lines: [...lines]
      .sort((a, b) => a.variant - b.variant)
      .map(line => ({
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
