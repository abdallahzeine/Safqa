import type { Language } from '../i18n/types';
import { formatWire, wireToCents } from './money';

let shopCurrency = 'SYP';

export function setShopCurrency(currency: string): void {
  if (currency && currency.trim()) {
    shopCurrency = currency.trim().toUpperCase();
  }
}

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
export function currencyLabel(lang: Language, currency?: string): string {
  const curr = (currency || shopCurrency || 'SYP').trim().toUpperCase();
  return lang === 'ar' ? ARABIC_CURRENCY_SYMBOLS[curr] || curr : curr;
}

/** Whole cents displayed in the configured shop currency. */
export function formatCents(cents: number, lang: Language, currency?: string): string {
  return `${formatAmount(formatWire(cents), lang)} ${currencyLabel(lang, currency)}`;
}

/** Rust's money text ("125.50", "-5.00") in the shop currency. */
export function formatMoney(wire: string, lang: Language, currency?: string): string {
  return formatCents(wireToCents(wire), lang, currency);
}
