import { useMemo } from 'react';
import { errorMessage } from '../api/client';
import { formatCents, formatMoney } from '../utils/format';
import { useLanguage } from './useLanguage';

export interface Format {
  /** Rust's money text ("125.50") in the shop's language and currency. */
  money: (wire: string) => string;
  /** Whole cents in the shop's language and currency. */
  moneyCents: (cents: number) => string;
  /** The message for a failed call, with any amount it names written the same way. */
  formatError: (err: unknown) => string;
}

export function useFormat(): Format {
  const { lang, t, currency } = useLanguage();
  return useMemo(() => {
    const money = (wire: string) => formatMoney(wire, lang, currency);
    return {
      money,
      moneyCents: (cents) => formatCents(cents, lang, currency),
      formatError: (err) => errorMessage(err, t, money),
    };
  }, [lang, t, currency]);
}
