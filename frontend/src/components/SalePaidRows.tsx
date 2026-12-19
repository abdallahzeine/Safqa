import type { Sale } from '../api/client';
import { useLanguage } from '../i18n/useLanguage';
import { formatCents, formatMoney } from '../utils/format';
import { sumCents } from '../utils/money';
import { paidByMethod } from '../utils/salePaid';
import { Row } from './ui';

/**
 * What a sale was paid, for its details: "Paid (Card)" when one method took the money, or "Paid" with a
 * smaller line under it for each method when several did. The methods come from the payments, not from the
 * sale's own method, which is only what was chosen at checkout.
 */
export function SalePaidRows({ sale }: { sale: Pick<Sale, 'method' | 'amount_paid' | 'payments'> }) {
  const { t, lang, currency } = useLanguage();
  const parts = paidByMethod(sale);
  const money = (cents: number) => formatCents(cents, lang, currency);

  if (parts.length === 0) return <Row label={t.tables.paid}>{formatMoney(sale.amount_paid, lang, currency)}</Row>;
  if (parts.length === 1) {
    return <Row label={`${t.tables.paid} (${t.status[parts[0].method]})`}>{money(parts[0].cents)}</Row>;
  }
  return (
    <>
      <Row label={t.tables.paid}>{money(sumCents(parts.map((part) => part.cents)))}</Row>
      {parts.map((part) => (
        <Row key={part.method} label={t.status[part.method]} className="ps-4 text-xs">
          {money(part.cents)}
        </Row>
      ))}
    </>
  );
}
