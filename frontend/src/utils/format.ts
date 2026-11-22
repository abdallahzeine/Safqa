import type { Language } from '../i18n/types';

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

/** Format money in the configured shop currency. No currency conversion — display only. */
export function formatMoney(value: number | string, lang: Language, currency?: string): string {
  const amount = typeof value === 'string' ? Number.parseFloat(value) : value;
  const formatted = new Intl.NumberFormat(lang === 'ar' ? 'ar-SY' : 'en-US', {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(Number.isNaN(amount) ? 0 : amount);

  const curr = (currency || shopCurrency || 'SYP').trim().toUpperCase();
  if (lang === 'ar') {
    const symbol = ARABIC_CURRENCY_SYMBOLS[curr] || curr;
    return `${formatted} ${symbol}`;
  }
  return `${formatted} ${curr}`;
}

/**
 * Format an ISO timestamp in the *device* timezone (Intl default).
 * The backend stores UTC; rendering stays local to the till device.
 */
export function formatDateTime(iso: string, lang: Language): string {
  return new Intl.DateTimeFormat(lang === 'ar' ? 'ar-SY' : 'en-GB', {
    dateStyle: 'medium',
    timeStyle: 'short',
  }).format(new Date(iso));
}

export function formatDate(iso: string, lang: Language): string {
  return new Intl.DateTimeFormat(lang === 'ar' ? 'ar-SY' : 'en-GB', {
    dateStyle: 'medium',
  }).format(new Date(iso));
}
