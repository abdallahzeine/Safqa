import type { Sale } from '../api/contracts.ts'

/**
 * How a sale was paid, in the words History shows: cash, card, pay later, part paid, a debt that has
 * been paid off, or (old sales) other.
 */
export type SaleKind = 'later' | 'part' | 'paid_off' | 'cash' | 'card' | 'other'

/**
 * A sale with nothing paid is "later" and a part-paid one is "part", whatever method was saved with it.
 * A fully paid sale that was left on credit at checkout is "paid_off": its saved method is only what
 * was chosen at checkout, and the debt may have been paid in another way. Any other fully paid sale is
 * named after its method.
 */
export function saleKind(sale: Pick<Sale, 'status' | 'method' | 'on_credit'>): SaleKind {
  if (sale.status === 'debt') return 'later'
  if (sale.status === 'partial') return 'part'
  if (sale.on_credit) return 'paid_off'
  return sale.method
}
