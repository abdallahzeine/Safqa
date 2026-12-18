import { parseMoney } from './money.ts'

/** Whether the fix-count form has a valid non-negative count and a non-blank reason. */
export function canSaveCountFix(amount: string, reason: string): boolean {
  return parseMoney(amount) !== null && reason.trim() !== ''
}
