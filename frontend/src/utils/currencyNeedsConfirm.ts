/**
 * True when changing the currency must be confirmed first: the code really changes
 * (outer spaces and letter case do not count) and there is at least one sale on record,
 * because old sales and receipts would show the new currency name with the same numbers.
 */
export function currencyNeedsConfirm(oldCode: string, newCode: string, salesCount: number): boolean {
  const changed = oldCode.trim().toUpperCase() !== newCode.trim().toUpperCase()
  return changed && salesCount >= 1
}
