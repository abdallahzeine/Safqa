import { useCallback, useMemo, useState } from 'react';
import { api, type UnifiedPayment } from '../api/client';
import { Async, Badge, Field, PageHeader, Panel, PeriodFilter, Stat, Stats, TableBox } from '../components/ui';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { formatDateTime, formatMoney } from '../utils/format';
import type { Period } from '../utils/period';
import { sumAmounts } from '../utils/saleMath';

const ALL_TIME: Period = { preset: 'allTime', from: '', to: '' };

// Local date parts: toISOString() is UTC and gives yesterday just after midnight.
function toISODate(d: Date): string {
  return `${d.getFullYear()}-${`${d.getMonth() + 1}`.padStart(2, '0')}-${`${d.getDate()}`.padStart(2, '0')}`;
}

/** Unified payments endpoint takes dates only, so presets resolve client-side. */
function periodRange({ preset, from, to }: Period): { from_date?: string; to_date?: string } {
  const now = new Date();
  if (preset === 'today') return { from_date: toISODate(now), to_date: toISODate(now) };
  if (preset === 'this_week') {
    const start = new Date(now);
    start.setDate(now.getDate() - ((now.getDay() + 6) % 7));
    return { from_date: toISODate(start), to_date: toISODate(now) };
  }
  if (preset === 'this_month') return { from_date: toISODate(new Date(now.getFullYear(), now.getMonth(), 1)), to_date: toISODate(now) };
  if (preset === 'custom') return { from_date: from || undefined, to_date: to || undefined };
  return {};
}

export default function PaymentsPage() {
  const { t, lang, currency } = useLanguage();
  const [period, setPeriod] = useState(ALL_TIME);
  const [methodFilter, setMethodFilter] = useState('all');

  const fetchPayments = useCallback(
    () => api.getUnifiedPayments({ ...periodRange(period), method: methodFilter === 'all' ? undefined : methodFilter }),
    [period, methodFilter],
  );
  const { data: payments, loading, error, reload } = useLoad<UnifiedPayment[]>(fetchPayments, []);

  const total = useMemo(() => sumAmounts(payments.map((p) => Number.parseFloat(p.amount))), [payments]);

  function kindLabel(kind: string): string {
    if (kind === 'sale') return t.payments.kindSale;
    if (kind === 'debt') return t.payments.kindDebt;
    if (kind === 'cash') return t.status.cash;
    return kind;
  }

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t.payments.title} desc={t.pageDescription.payments} />

      <Panel>
        <div className="flex flex-wrap items-end gap-4">
          <PeriodFilter value={period} onChange={setPeriod} />
          <Field label={t.forms.method}>
            <select className="select select-sm" value={methodFilter} onChange={(e) => setMethodFilter(e.target.value)}>
              <option value="all">{t.payments.allMethods}</option>
              <option value="cash">{t.status.cash}</option>
              <option value="card">{t.status.card}</option>
              <option value="other">{t.status.other}</option>
            </select>
          </Field>
          <button
            type="button"
            className="btn btn-ghost btn-sm ms-auto"
            onClick={() => {
              setPeriod(ALL_TIME);
              setMethodFilter('all');
            }}
          >
            {t.actions.clearFilters}
          </button>
        </div>
      </Panel>

      <Stats>
        <Stat title={t.dashboard.totalOrders} value={payments.length} />
        <Stat title={t.dashboard.totalRevenue} value={formatMoney(total, lang, currency)} tone="text-primary" />
      </Stats>

      <Async loading={loading} error={error} onRetry={() => void reload()} empty={payments.length === 0} emptyText={t.payments.noPayments} rows={6}>
        <TableBox>
          <table className="table table-zebra">
            <thead>
              <tr>
                <th>{t.tables.date}</th>
                <th>{t.tables.status}</th>
                <th>{t.tables.amount}</th>
                <th>{t.tables.method}</th>
                <th>{t.payments.related}</th>
              </tr>
            </thead>
            <tbody>
              {payments.map((p) => {
                const customer = (p.customer_name || '').trim();
                return (
                  <tr key={p.id}>
                    <td className="text-xs">{formatDateTime(p.occurred_at, lang)}</td>
                    <td>{p.kind ? <Badge code={p.kind}>{kindLabel(p.kind)}</Badge> : '—'}</td>
                    <td className="font-bold">{formatMoney(p.amount, lang, currency)}</td>
                    <td>
                      <Badge code={p.method}>{t.status[p.method as keyof typeof t.status] || p.method}</Badge>
                    </td>
                    <td className="text-xs">
                      {customer && <span className="font-medium">{customer} </span>}
                      {p.order_number != null && <span className="font-mono opacity-70">#{p.order_number}</span>}
                      {!customer && p.order_number == null && '—'}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </TableBox>
      </Async>
    </div>
  );
}
