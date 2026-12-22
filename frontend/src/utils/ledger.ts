import type { LedgerEntry } from '../api/contracts.ts'
import { wireToCents } from './money.ts'

/** How much of a line of goods on a customer's account came back. */
export function ledgerItemState(quantity: number, returned: number): 'none' | 'part' | 'all' {
  if (returned <= 0) return 'none'
  return returned < quantity ? 'part' : 'all'
}

/** What is still owed on a debt. Only an open one owes: a cancelled debt may still hold a balance from the old shop. */
export function debtOwedCents(debt: { status: Extract<LedgerEntry, { kind: 'debt' }>['status']; remaining_balance: string }): number {
  return debt.status === 'open' ? wireToCents(debt.remaining_balance) : 0
}
