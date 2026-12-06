import type { Sale } from '../api/client'
import { cancelConsequence } from './cancelConsequence'
import { wireToCents } from './money'

interface RefundLimits {
  cash: number
  card: number
  other: number
}

export function refundAmounts(value: number, remainingDebt: number, limits: RefundLimits) {
  const debt = Math.min(value, remainingDebt)
  const refund = value - debt
  const other = Math.max(0, refund - limits.cash - limits.card)
  const minCash = Math.max(0, refund - other - limits.card)
  const maxCash = Math.min(refund - other, limits.cash)
  return { debt, refund, other, minCash, maxCash }
}

export function remainingItems(sale: Sale) {
  const totals = new Map<number, number>()
  for (const entry of sale.returns) {
    for (const line of entry.lines) {
      totals.set(line.item_id, (totals.get(line.item_id) ?? 0) + line.quantity)
    }
  }
  return sale.items.map(item => {
    const returned = totals.get(item.id) ?? 0
    return { ...item, returned, available: sale.is_cancelled ? 0 : item.quantity - returned }
  })
}

export function availableRefunds(sale: Sale): RefundLimits {
  const paid = cancelConsequence({ ...sale, customer_name: null })
  const limits = { cash: paid.cashCents + paid.drawerCents, card: paid.cardCents, other: paid.otherCents }
  limits[sale.method] += Math.max(0, wireToCents(sale.amount_paid) - limits.cash - limits.card - limits.other)
  for (const entry of sale.returns) {
    limits.cash -= wireToCents(entry.refund_cash)
    limits.card -= wireToCents(entry.refund_card)
    limits.other -= wireToCents(entry.refund_other)
  }
  return limits
}
