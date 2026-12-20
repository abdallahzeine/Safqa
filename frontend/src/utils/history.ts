import type { CommandInput, Sale } from '../api/contracts';
import { sumCents, wireToCents } from './money';
import type { periodParams } from './period';

export type SalesRequest = CommandInput<'sales_list'>;

/** What the one filter list on History offers. Only "Cancelled" shows cancelled sales. */
export type SaleFilter = 'all' | 'cash' | 'card' | 'later' | 'part' | 'paid_off' | 'cancelled';

/** History shows this many sales at a time. */
export const HISTORY_PAGE_SIZE = 50;

// What each choice means to Rust's own filters. Cash and Card are the sales paid in full at
// checkout: a credit sale that was paid off later is under "Debt paid off", whatever method paid it.
const FILTER_PARAMS: Record<Exclude<SaleFilter, 'all'>, Pick<SalesRequest, 'status' | 'method' | 'on_credit' | 'is_cancelled'>> = {
  cash: { status: 'paid', method: 'cash', on_credit: false, is_cancelled: false },
  card: { status: 'paid', method: 'card', on_credit: false, is_cancelled: false },
  later: { status: 'debt', is_cancelled: false },
  part: { status: 'partial', is_cancelled: false },
  paid_off: { status: 'paid', on_credit: true, is_cancelled: false },
  cancelled: { is_cancelled: true },
};

/**
 * The request for one page of History: the period (`periodParams` of the chosen period, null while a
 * custom range is unfinished), the filter, the search, and where the page starts. Null when the period
 * asks for nothing yet.
 */
export function salesRequest(
  dates: ReturnType<typeof periodParams>,
  filter: SaleFilter,
  search: string,
  offset: number,
): SalesRequest | null {
  if (dates === null) return null;
  const request: SalesRequest = { ...dates, ...(filter === 'all' ? {} : FILTER_PARAMS[filter]) };
  if (search !== '') request.search = search;
  return { ...request, limit: HISTORY_PAGE_SIZE, offset };
}

/**
 * How a sale was paid, in the words History shows: cash, card, pay later, part paid, a debt that has
 * been paid off, a sale whose items were returned (cancel excluded), or (old sales) other.
 */
export type SaleKind = 'later' | 'part' | 'paid_off' | 'returned' | 'cash' | 'card' | 'other';

type ReturnSummary = { readonly is_cancel: boolean; readonly total: string };

/** Total value in cents of non-cancel returns recorded on a sale. */
export function returnedCents(sale: { readonly returns: readonly ReturnSummary[] }): number {
  return sumCents(sale.returns.filter((entry) => !entry.is_cancel).map((entry) => wireToCents(entry.total)));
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
    readonly total: string;
    readonly amount_paid: string;
    readonly returns: readonly ReturnSummary[];
  },
): SaleKind {
  const returned = returnedCents(sale);
  if (returned > 0 && returned >= wireToCents(sale.total)) return 'returned';
  if (sale.status === 'debt') return 'later';
  if (sale.status === 'partial') return 'part';
  if (sale.on_credit) {
    return wireToCents(sale.amount_paid) === 0 && returned > 0 ? 'returned' : 'paid_off';
  }
  return sale.method;
}
