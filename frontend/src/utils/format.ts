import type { Product } from '../api/contracts';
import type { Language } from '../i18n/types';
import { formatWire, wireToCents } from './money';

// Printed and previewed documents are worded by Rust (`currency_label` in
// src-tauri/src/document_format.rs). It has this same table, except TRY, which paper prints as
// its code because the receipt font has no lira sign. src-tauri/tests/fixtures/currency-labels.json
// holds the cases both sides are tested against, so the two cannot drift apart.
const ARABIC_CURRENCY_SYMBOLS: Record<string, string> = {
  SYP: 'ل.س',
  USD: '$',
  EUR: '€',
  SAR: 'ر.س',
  AED: 'د.إ',
  EGP: 'ج.م',
  JOD: 'د.أ',
  TRY: '₺',
  KWD: 'د.ك',
  QAR: 'ر.ق',
};

/** Format validated wire money with grouping and two decimals, without converting to a float. */
export function formatAmount(wire: string, lang: Language): string {
  return new Intl.NumberFormat(lang === 'ar' ? 'ar-SY' : 'en-US', {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(wire as `${number}`);
}

/** What follows an amount: the code in English, and in Arabic the symbol when there is one. */
export function currencyLabel(lang: Language, currency: string): string {
  const curr = currency.trim().toUpperCase();
  return lang === 'ar' ? ARABIC_CURRENCY_SYMBOLS[curr] || curr : curr;
}

/** Whole cents displayed in the given currency. */
export function formatCents(cents: number, lang: Language, currency: string): string {
  return `${formatAmount(formatWire(cents), lang)} ${currencyLabel(lang, currency)}`;
}

/** Rust's money text ("125.50", "-5.00") in the given currency. */
export function formatMoney(wire: string, lang: Language, currency: string): string {
  return formatCents(wireToCents(wire), lang, currency);
}

/**
 * What a product sells for: the lowest then the highest price of its active sizes, or one amount
 * when they all match. A product with no active size shows its own price.
 */
export function priceRange(
  product: Pick<Product, 'price' | 'variants'>,
  lang: Language,
  currency: string,
): [low: string, high?: string] {
  const prices = product.variants.filter((v) => v.is_active).map((v) => wireToCents(v.price));
  if (prices.length === 0) return [formatMoney(product.price, lang, currency)];
  const low = Math.min(...prices);
  const high = Math.max(...prices);
  if (low === high) return [formatCents(low, lang, currency)];
  return [formatCents(low, lang, currency), formatCents(high, lang, currency)];
}
