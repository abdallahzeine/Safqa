import { api } from '../api/client';

/**
 * Whether the shop has any sale on record, cancelled ones too (their receipts show the currency as
 * well): 1 if there is at least one, else 0. One page of one sale answers it.
 */
export async function countSales(): Promise<number> {
  try {
    const { rows } = await api.salesPage({ limit: 1 });
    return rows.length;
  } catch {
    // Cannot tell, so ask anyway: a question nobody needed costs less than relabelled old sales.
    return 1;
  }
}
