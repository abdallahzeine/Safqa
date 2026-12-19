import type { CommandInput } from '../api/contracts';
import type { periodParams } from './period';

export type SalesRequest = CommandInput<'sales_list'>;

/** What the one filter list on History offers. Only "Cancelled" shows cancelled sales. */
export type SaleKind = 'all' | 'cash' | 'card' | 'later' | 'part' | 'paid_off' | 'cancelled';

/** History shows this many sales at a time. */
export const HISTORY_PAGE_SIZE = 50;

// What each choice means to Rust's own filters. Cash and Card are the sales paid in full at
// checkout: a credit sale that was paid off later is under "Debt paid off", whatever method paid it.
const KIND_FILTERS: Record<Exclude<SaleKind, 'all'>, Pick<SalesRequest, 'status' | 'method' | 'on_credit' | 'is_cancelled'>> = {
  cash: { status: 'paid', method: 'cash', on_credit: false, is_cancelled: false },
  card: { status: 'paid', method: 'card', on_credit: false, is_cancelled: false },
  later: { status: 'debt', is_cancelled: false },
  part: { status: 'partial', is_cancelled: false },
  paid_off: { status: 'paid', on_credit: true, is_cancelled: false },
  cancelled: { is_cancelled: true },
};

/**
 * The request for one page of History: the period (`periodParams` of the chosen period, null while a
 * custom range is unfinished), the kind, the search, and where the page starts. Null when the period
 * asks for nothing yet.
 */
export function salesRequest(
  dates: ReturnType<typeof periodParams>,
  kind: SaleKind,
  search: string,
  offset: number,
): SalesRequest | null {
  if (dates === null) return null;
  const request: SalesRequest = { ...dates, ...(kind === 'all' ? {} : KIND_FILTERS[kind]) };
  if (search !== '') request.search = search;
  return { ...request, limit: HISTORY_PAGE_SIZE, offset };
}
