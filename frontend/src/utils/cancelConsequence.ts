import type { Sale } from '../api/contracts.ts'
import { wireToCents } from './money.ts'

/**
 * A sale as the cancel prompt needs it. The money comes from the sale-details reply;
 * the reply has no customer, so the screen looks the name up from the sale's debt.
 */
export type CancelSale = {
  /** Everything the customer has paid on this sale (checkout plus any later debt payments). */
  payments: readonly (Pick<Sale['payments'][number], 'method' | 'cash_attached'> & { amount: string })[]
  /** What the customer still owes on this sale. */
  remaining: string
  /** The debt customer of this sale, or null when the sale has none. */
  customer_name: string | null
}

export interface CancelConsequence {
  /** Cash that went into a drawer, so it comes out of the drawer. */
  drawerCents: number
  /** Cash that never entered a drawer: given back with no drawer movement. */
  cashCents: number
  /** Money to give back on the card. */
  cardCents: number
  /** Money paid with the old method "other". */
  otherCents: number
  /** The customer whose debt cancelling clears, or null when no debt is left. */
  clearsDebtOf: string | null
  /** How much that customer still owed on this sale. */
  debtCents: number
}

/** What cancelling a sale does: money to give back, and whose debt is cleared. */
export function cancelConsequence(sale: CancelSale): CancelConsequence {
  const refunds = { drawerCents: 0, cashCents: 0, cardCents: 0, otherCents: 0 }
  for (const payment of sale.payments) {
    // The same rule as Rust (cancellation.rs): only cash marked as attached is in a drawer.
    const part = payment.method === 'cash'
      ? payment.cash_attached === true ? 'drawerCents' : 'cashCents'
      : payment.method === 'card' ? 'cardCents' : 'otherCents'
    refunds[part] += wireToCents(payment.amount)
  }

  const owedCents = wireToCents(sale.remaining)
  const customer = (sale.customer_name ?? '').trim()
  const clearsDebt = owedCents > 0 && customer !== ''
  return {
    ...refunds,
    clearsDebtOf: clearsDebt ? customer : null,
    debtCents: clearsDebt ? owedCents : 0,
  }
}
