import type { RegisterMovement } from '../api/contracts.ts'
import type { Language } from '../i18n/types.ts'
import { parseMoney, wireToCents } from './money.ts'

export type CountCheck =
  | { kind: 'empty' }
  | { kind: 'invalid' }
  /** `difference` is the typed amount less the reference, in cents; null with nothing to compare with. */
  | { kind: 'ok'; cents: number; difference: number | null }

/** Cash a person typed, against the last closing count (opening) or the expected amount (closing). */
export function countCheck(typed: string, reference: string | null): CountCheck {
  if (typed.trim() === '') return { kind: 'empty' }
  const cents = parseMoney(typed)
  if (cents === null) return { kind: 'invalid' }
  return { kind: 'ok', cents, difference: reference === null ? null : cents - wireToCents(reference) }
}

// The same words as `system_reason` in src-tauri/src/register.rs, which saves them in the receipt language.
const SALE_REASONS = [
  { en: 'Cancelled sale #', ar: 'إلغاء البيع #' },
  { en: 'Returned items from sale #', ar: 'مرتجع من البيع #' },
]
const COLLECTION = { en: 'Debt collection:', ar: 'تحصيل دين:' }
const LANGUAGES = ['en', 'ar'] as const

/**
 * A movement's reason for the screen. The app's own reasons are written in the screen's language;
 * what a person typed, and any text not known, stays as saved. A reversed payment is linked to the
 * payment too, but the owner types its reason, so only a collection's own movement counts.
 */
export function movementReason(
  { kind, reason, sale, debt_payment }: Pick<RegisterMovement, 'kind' | 'reason'> & { sale: number | null; debt_payment: number | null },
  lang: Language,
): string {
  for (const from of LANGUAGES) {
    if (sale !== null) {
      for (const words of SALE_REASONS) {
        const number = reason.startsWith(words[from]) ? reason.slice(words[from].length) : ''
        if (/^\d+$/.test(number)) return `${words[lang]}${number}`
      }
    }
    if (kind === 'debt_payment' && debt_payment !== null && reason.startsWith(COLLECTION[from])) {
      return `${COLLECTION[lang]}${reason.slice(COLLECTION[from].length)}`
    }
  }
  return reason
}
