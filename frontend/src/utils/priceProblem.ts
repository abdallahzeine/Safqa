import { asciiDigits } from './digits.ts'
import { parseMoney } from './money.ts'

/** What is wrong with a typed price, one reason per message at the field. */
export type PriceProblem =
  | 'required'
  | 'not_number'
  | 'too_many_decimals'
  | 'not_positive'
  | 'too_big'

// A sign, whole digits, and optionally "." with more digits: the shape of any typed number.
const TYPED_NUMBER = /^(-?)(\d*)(?:\.(\d*))?$/

/**
 * The first thing wrong with a typed price, or `null` when it can be saved.
 * A saved price is above 0 and at most 9,999,999,999.99 with two decimals at most.
 */
export function priceProblem(text: string): PriceProblem | null {
  if (text.trim() === '') return 'required'
  const typed = asciiDigits(text)
  if (typed === '') return 'not_number'

  const match = TYPED_NUMBER.exec(typed)
  if (match === null) return 'not_number'

  const [, sign, whole, fraction = ''] = match
  if (whole === '' && fraction === '') return 'not_number'
  if (fraction.length > 2) return 'too_many_decimals'
  if (sign === '-') return 'not_positive'

  // The shape is fine now, so `parseMoney` only refuses an amount above the maximum.
  const cents = parseMoney(typed)
  if (cents === null) return 'too_big'
  if (cents === 0) return 'not_positive'
  return null
}
