import type { Language } from '../i18n/types';
import { formatWire, wireToCents } from './money';

let shopCurrency = 'SYP';

export function setShopCurrency(currency: string): void {
  if (currency && currency.trim()) {
    shopCurrency = currency.trim().toUpperCase();
  }
}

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

/** Whole cents displayed in the configured shop currency. */
export function formatCents(cents: number, lang: Language, currency?: string): string {
  const formatted = formatAmount(formatWire(cents), lang);
  const curr = (currency || shopCurrency || 'SYP').trim().toUpperCase();
  if (lang === 'ar') {
    const symbol = ARABIC_CURRENCY_SYMBOLS[curr] || curr;
    return `${formatted} ${symbol}`;
  }
  return `${formatted} ${curr}`;
}

/** Rust's money text ("125.50", "-5.00") in the shop currency. */
export function formatMoney(wire: string, lang: Language, currency?: string): string {
  return formatCents(wireToCents(wire), lang, currency);
}
