// Pure sale/amount math helpers — no React/i18n imports.
// Display formatting stays in utils/format.ts; wire payloads use toMoneyString().
export const AMOUNT_RE = /^(?:\d+(?:\.\d{1,2})?|\.\d{1,2})$/;

export const EPS = 1e-9;

export function parseAmount(value: string | null | undefined): number | null {
  if (value === null || value === undefined) return null;
  const trimmed = value.trim();
  if (!AMOUNT_RE.test(trimmed)) return null;
  const n = Number.parseFloat(trimmed);
  return Number.isFinite(n) ? n : null;
}

export function isPositiveAmount(value: string | null | undefined): boolean {
  const n = parseAmount(value);
  return n !== null && n > 0;
}

export function isNonNegativeAmount(value: string | null | undefined): boolean {
  const n = parseAmount(value);
  return n !== null && n >= 0;
}

export function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

/** Unclamped: total - paid rounded to cents (may be negative). */
export function remaining(total: number, paid: number): number {
  return Math.round((total - paid) * 100) / 100;
}

/** Clamped at zero for display. */
export function remainingClamped(total: number, paid: number): number {
  return Math.max(0, Math.round((total - paid) * 100) / 100);
}

export function sumAmounts(xs: readonly number[]): number {
  return xs.reduce((sum, v) => sum + v, 0);
}

export function toMoneyString(n: number): string {
  return n.toFixed(2);
}

/** True only when the backend explicitly reports the cash missed the drawer. */
export function isCashMissed(cashAttached: boolean | null | undefined): boolean {
  return cashAttached === false;
}

/** Fresh idempotency key per checkout attempt — reuse on retry, regenerate per dialog open. */
export function newClientReference(): string {
  try {
    const c = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
    if (c?.randomUUID) return c.randomUUID();
  } catch {
    /* storage/crypto unavailable — fall through to Math.random fallback */
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (ch) => {
    const r = Math.floor(Math.random() * 16);
    const v = ch === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}
