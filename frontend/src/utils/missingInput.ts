import { parseMoney } from './money.ts'

/** What still keeps Confirm grey in the return and cancel windows, or null when it may be pressed. */
export function returnMissing({ selectedCount, reason, cashOk }: {
  cancel: boolean
  selectedCount: number
  reason: string
  cashOk: boolean
}): 'items' | 'cash' | 'reason' | null {
  if (selectedCount === 0) return 'items'
  if (!cashOk) return 'cash'
  return reason.trim() === '' ? 'reason' : null
}

/** The same for cash in and out. `invalid` marks something typed wrongly, not just left empty. */
export function movementMissing(amountText: string, reason: string): { field: 'amount' | 'reason'; invalid: boolean } | null {
  if (amountText.trim() === '') return { field: 'amount', invalid: false }
  const cents = parseMoney(amountText)
  if (cents === null || cents === 0) return { field: 'amount', invalid: true }
  return reason.trim() === '' ? { field: 'reason', invalid: false } : null
}
