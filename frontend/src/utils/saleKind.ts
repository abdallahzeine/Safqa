import type { Sale } from '../api/contracts.ts'
import { sumCents, wireToCents } from './money.ts'

/**
 * How a sale was paid, in the words History shows: cash, card, pay later, part paid, a debt that has
 * been paid off, a sale whose items were returned (cancel excluded), or (old sales) other.
 */
export type SaleKind = 'later' | 'part' | 'paid_off' | 'returned' | 'cash' | 'card' | 'other'

type ReturnSummary = { readonly is_cancel: boolean; readonly total: string }

/** Total value in cents of non-cancel returns recorded on a sale. */
export function returnedCents(sale: { readonly returns: readonly ReturnSummary[] }): number {
  return sumCents(sale.returns.filter((entry) => !entry.is_cancel).map((entry) => wireToCents(entry.total)))
}

/**
 * A sale whose non-cancel returns cover its whole total is "returned", whatever it was paid with.
 * A sale with nothing paid is "later" and a part-paid one is "part", whatever method was saved with
 * it. A fully paid sale that was left on credit at checkout is "paid_off" when payments covered
 * something, or "returned" when returns cleared it with nothing paid. Any other fully paid sale is
 * named after its method.
 */
export function saleKind(
  sale: Pick<Sale, 'status' | 'method' | 'on_credit'> & {
    readonly total: string
    readonly amount_paid: string
    readonly returns: readonly ReturnSummary[]
  },
): SaleKind {
  const returned = returnedCents(sale)
  if (returned > 0 && returned >= wireToCents(sale.total)) return 'returned'
  if (sale.status === 'debt') return 'later'
  if (sale.status === 'partial') return 'part'
  if (sale.on_credit) {
    return wireToCents(sale.amount_paid) === 0 && returned > 0 ? 'returned' : 'paid_off'
  }
  return sale.method
}
