import { parseMoney } from './money.ts'

/** What the counted cash means for the drawer: how much was counted and how far it is from expected. */
export interface CloseDifference {
  countedCents: number
  /** Counted minus expected: below zero is a shortage, above zero a surplus, zero is exact. */
  differenceCents: number
}

/**
 * The typed count compared with what the drawer should hold.
 * `null` while the text is empty or is not a valid amount, so the form cannot close the drawer yet.
 */
export function closeDifference(countedText: string, expectedCents: number): CloseDifference | null {
  const countedCents = parseMoney(countedText)
  if (countedCents === null) return null
  return { countedCents, differenceCents: countedCents - expectedCents }
}
