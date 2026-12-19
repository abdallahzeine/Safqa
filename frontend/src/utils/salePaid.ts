import type { Sale } from '../api/contracts.ts'
import { sumCents, wireToCents } from './money.ts'

/** What was paid on a sale with one method, in cents. */
export interface PaidPart {
  method: Sale['method']
  cents: number
}

const METHODS = ['cash', 'card', 'other'] as const

/**
 * What a sale has been paid so far, one part for each method that took money, in the same order
 * every time (cash, card, other). A sale's own `method` is only what was chosen at checkout, so a sale
 * left on credit and paid off by card shows card here. An old sale with no payment rows falls back to
 * its `method` for what it says was paid. Nothing paid gives no parts.
 */
export function paidByMethod(sale: Pick<Sale, 'method' | 'amount_paid' | 'payments'>): PaidPart[] {
  if (sale.payments.length === 0) {
    const cents = wireToCents(sale.amount_paid)
    return cents > 0 ? [{ method: sale.method, cents }] : []
  }
  return METHODS
    .map((method) => ({
      method,
      cents: sumCents(sale.payments.filter((payment) => payment.method === method).map((payment) => wireToCents(payment.amount))),
    }))
    .filter((part) => part.cents > 0)
}
