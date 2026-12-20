import type { Sale } from '../api/client';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { sumCents } from '../utils/money';
import { paidByMethod } from '../utils/salePaid';
import { Row } from './ui';

/**
 * What a sale was paid, for its details: "Paid (Card)" when one method took the money, or "Paid" with a
 * smaller line under it for each method when several did. The methods come from the payments, not from the
 * sale's own method, which is only what was chosen at checkout.
 */
export function SalePaidRows({ sale }: { sale: Pick<Sale, 'method' | 'amount_paid' | 'payments'> }) {
  const { t } = useLanguage();
  const { money, moneyCents } = useFormat();
  const parts = paidByMethod(sale);

  if (parts.length === 0) return <Row label={t.tables.paid}>{money(sale.amount_paid)}</Row>;
  if (parts.length === 1) {
    return <Row label={`${t.tables.paid} (${t.status[parts[0].method]})`}>{moneyCents(parts[0].cents)}</Row>;
  }
  return (
    <>
      <Row label={t.tables.paid}>{moneyCents(sumCents(parts.map((part) => part.cents)))}</Row>
      {parts.map((part) => (
        <Row key={part.method} label={t.status[part.method]} className="ps-4 text-xs">
          {moneyCents(part.cents)}
        </Row>
      ))}
    </>
  );
}
