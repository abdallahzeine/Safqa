import { asciiDigits } from './digits.ts'

// Money is always whole cents (a safe integer) inside React. Rust sends and
// receives strings such as "125.50". Nothing here uses floating-point maths.

// 9 999 999 999.99, the largest amount the app accepts (mirrors Rust's MAX_CENTS).
export const MAX_CENTS = 999_999_999_999

// What a person types: digits, then optionally "." and up to two more digits.
const TYPED_AMOUNT = /^(\d*)(?:\.(\d{0,2}))?$/
// What Rust sends: an optional "-", digits, ".", exactly two decimals.
const WIRE_AMOUNT = /^(-?)(\d+)\.(\d{2})$/

function toSafeCents(whole: string, fraction: string): number {
  return parseInt(whole, 10) * 100 + parseInt(fraction, 10)
}

function parseTypedCents(text: string): number | null {
  const match = TYPED_AMOUNT.exec(asciiDigits(text))
  if (match === null) return null

  const whole = match[1]
  const fraction = match[2] ?? ''
  if (whole === '' && fraction === '') return null

  // Over 14 whole digits exceeds Number.MAX_SAFE_INTEGER once multiplied by 100.
  const wholeDigits = whole.replace(/^0+/, '') || '0'
  if (wholeDigits.length > 14) return null

  const cents = toSafeCents(wholeDigits, fraction.padEnd(2, '0'))
  return Number.isSafeInteger(cents) ? cents : null
}

/** Typed text to cents, or null when it is not a valid, non-negative amount in range. */
export function parseMoney(text: string): number | null {
  const cents = parseTypedCents(text)
  return cents !== null && cents <= MAX_CENTS ? cents : null
}

/**
 * Typed payment text to safe-integer cents. A customer's total may exceed MAX_CENTS, so this does not
 * cap it; one payment may not, and DebtPaymentForm checks that.
 */
export function parsePaymentAmount(text: string): number | null {
  return parseTypedCents(text)
}

/** Rust's money text ("125.50", "-5.00") to cents. Anything else is a bug, so it throws. */
export function wireToCents(wire: string): number {
  const match = WIRE_AMOUNT.exec(wire)
  if (match === null) throw new Error(`Not a money value from Rust: "${wire}"`)

  const cents = toSafeCents(match[2], match[3])
  if (!Number.isSafeInteger(cents)) throw new Error(`Money value is too large: "${wire}"`)
  return match[1] === '-' && cents !== 0 ? -cents : cents
}

/** Cents to Rust's money text: 1250 gives "12.50" and -500 gives "-5.00". */
export function formatWire(cents: number): string {
  if (!Number.isSafeInteger(cents)) throw new Error(`Cents must be a whole number: ${cents}`)

  const absolute = Math.abs(cents)
  const whole = Math.floor(absolute / 100)
  const fraction = String(absolute % 100).padStart(2, '0')
  return `${cents < 0 ? '-' : ''}${whole}.${fraction}`
}

/** Cents as text for an input box only, with no empty zeros: "5000" or "2.50". */
export function formatBox(cents: number): string {
  return formatWire(cents).replace(/\.00$/, '')
}

/** A wire price times a whole quantity, in cents. */
export function lineTotal(priceWire: string, quantity: number): number {
  if (!Number.isInteger(quantity)) throw new Error(`Quantity must be a whole number: ${quantity}`)

  const total = wireToCents(priceWire) * quantity
  if (!Number.isSafeInteger(total)) throw new Error('Line total is too large')
  return total
}

/** Adds a list of cents. */
export function sumCents(list: readonly number[]): number {
  const total = list.reduce((sum, cents) => sum + cents, 0)
  if (!Number.isSafeInteger(total)) throw new Error('Total is too large')
  return total
}

/** True when every line total and the sum stay safe integers at or below MAX_CENTS. */
export function cartTotalsWithinLimit(
  lines: readonly { expected_unit_price: string; quantity: number }[],
): boolean {
  let total = 0
  for (const line of lines) {
    if (!Number.isSafeInteger(line.quantity) || line.quantity < 0) return false
    let unit: number
    try {
      unit = wireToCents(line.expected_unit_price)
    } catch {
      return false
    }
    if (unit < 0 || unit > MAX_CENTS) return false
    const lineCents = unit * line.quantity
    if (!Number.isSafeInteger(lineCents) || lineCents > MAX_CENTS) return false
    total += lineCents
    if (!Number.isSafeInteger(total) || total > MAX_CENTS) return false
  }
  return true
}
