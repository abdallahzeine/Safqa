import { wireToCents } from './money.ts'

/**
 * How net sales is reached: total sales less returns. Rust computes `net_sales` as
 * `summary.total_sales - returns.total`. `returns` includes cancellations of earlier sales, and
 * `cancelled` (made and cancelled inside the report) was never in total sales, so it is not taken
 * off. Zero parts are left out; empty when nothing was taken off.
 */
export function netSalesParts(report: {
  summary: { total_sales: string }
  returns: { total: string }
}): { key: 'sales' | 'returns'; cents: number }[] {
  const sales = wireToCents(report.summary.total_sales)
  const returns = wireToCents(report.returns.total)
  if (returns === 0) return []
  const parts: { key: 'sales' | 'returns'; cents: number }[] = [{ key: 'returns', cents: returns }]
  if (sales !== 0) parts.unshift({ key: 'sales', cents: sales })
  return parts
}
