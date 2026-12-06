import type { Sale } from '../api/contracts.ts'

/** How a sale was paid, in the words History shows: cash, card, pay later, part paid, or (old sales) other. */
export type SaleKind = 'later' | 'part' | 'cash' | 'card' | 'other'

/**
 * A sale with nothing paid is "later" and a part-paid one is "part", whatever method was saved with it.
 * A fully paid sale is named after its method.
 */
export function saleKind(sale: Pick<Sale, 'status' | 'method'>): SaleKind {
  if (sale.status === 'debt') return 'later'
  if (sale.status === 'partial') return 'part'
  return sale.method
}
