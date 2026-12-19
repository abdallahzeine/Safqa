// Invisible direction marks copied from RTL screens, plus BOM.
const DIRECTION_MARKS = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069\uFEFF]/g
// Currency labels the screen appends after a space (matches ARABIC_CURRENCY_SYMBOLS in format.ts).
const TRAILING_CURRENCY = /[\s\u00A0\u202F]+(?:SYP|USD|EUR|SAR|AED|EGP|JOD|TRY|KWD|QAR|ل\.س|ر\.س|د\.إ|ج\.م|د\.أ|د\.ك|ر\.ق|\$|€|₺)$/
// Properly grouped thousands using one separator kind ("," or "٬").
const GROUPED_NUMBER = /^(-?[1-9]\d{0,2})([,٬])\d{3}(?:\2\d{3})*(?:\.\d*)?$/

/** Converts typed Arabic/Persian digits, decimal mark, and valid grouping to plain ASCII. */
export function asciiDigits(text: string): string {
  const cleaned = text
    .replace(DIRECTION_MARKS, '')
    .trim()
    .replace(TRAILING_CURRENCY, '')

  let out = ''
  for (const ch of cleaned) {
    const code = ch.charCodeAt(0)
    if (code >= 0x0660 && code <= 0x0669) {
      out += String(code - 0x0660)
    } else if (code >= 0x06f0 && code <= 0x06f9) {
      out += String(code - 0x06f0)
    } else if (code === 0x066b) {
      out += '.'
    } else {
      out += ch
    }
  }

  return GROUPED_NUMBER.test(out) ? out.replace(/[,٬]/g, '') : out
}

/** Typed whole-number text to a non-negative safe integer, or null when invalid. */
export function parseWholeNumber(text: string): number | null {
  const normalized = asciiDigits(text)
  if (!/^\d+$/.test(normalized)) return null
  const value = Number.parseInt(normalized, 10)
  return Number.isSafeInteger(value) ? value : null
}
