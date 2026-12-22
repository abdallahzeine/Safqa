import { useCallback, useMemo, useState } from 'react';
import { api, variantLabel, type RegisterSession, type SalesReport } from '../api/client';
import type { Id } from '../api/contracts';
import { DocumentPreview } from '../components/DocView';
import { PeriodFilter } from '../components/PeriodFilter';
import PrintWarning from '../components/PrintWarning';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Button, Field, PageHeader, Panel, Row, Stat, Stats, TableBox } from '../components/ui';
import { useLoad } from '../hooks';
import type { Strings } from '../i18n/types';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { formatDateTime } from '../utils/dates';
import { wireToCents } from '../utils/money';
import { netSalesParts } from '../utils/netSales';
import { DEFAULT_PERIOD, type Period } from '../utils/period';
import { reportLines, reportRequests } from '../utils/reports';

const RANK_TONE = ['badge-primary', 'badge-secondary'];

/**
 * One key per Best Sellers row. Rust groups the rows by these four fields, so two rows never share
 * them; the ids alone do when a product or size was renamed in the period.
 */
function bestSellerKey(item: SalesReport['best_sellers'][number]): string {
  return JSON.stringify([item.product_id, item.variant_id, item.product_name, item.variant_name]);
}

/** What the report is limited to, in words: the shift and the cashier, when it has them. */
function scopeLines(report: SalesReport, t: Strings, timeZone: string): string[] {
  const lines: string[] = [];
  const { shift, cashier } = report;
  if (shift) {
    const time = formatDateTime(shift.opened_at, timeZone);
    const opener = shift.opened_by_username;
    lines.push(opener === null
      ? t.reports.forShiftNoUser.replace('{time}', () => time)
      : t.reports.forShift.replace('{time}', () => time).replace('{user}', () => opener));
  }
  if (cashier) lines.push(t.reports.forCashier.replace('{user}', () => cashier.username));
  return lines;
}

// Unicode isolates (LRI, FSI, PDI): inside an Arabic menu the time and the name keep their own direction.
const TIME_START = String.fromCharCode(0x2066);
const NAME_START = String.fromCharCode(0x2068);
const ISOLATE_END = String.fromCharCode(0x2069);

/** A shift in the menu: "18/12/2026 01:50 · mo – open". */
function shiftLabel(shift: RegisterSession, timeZone: string, openText: string): string {
  const time = `${TIME_START}${formatDateTime(shift.opened_at, timeZone)}${ISOLATE_END}`;
  const opener = shift.opened_by_username === null ? '' : ` · ${NAME_START}${shift.opened_by_username}${ISOLATE_END}`;
  return `${time}${opener}${shift.closed_at === null ? ` – ${openText}` : ''}`;
}

function ReportBody({ report }: { report: SalesReport }) {
  const { t } = useLanguage();
  const { money, moneyCents } = useFormat();
  const { settings } = useShopSettings();
  const emptyMessage = useEmptyText();
  const limits = scopeLines(report, t, settings.timeZone);
  const lineLabels = {
    cash: t.status.cash,
    card: t.status.card,
    other: t.status.other,
    later: t.reports.payLater,
    collected: t.reports.collectedFromDebts,
  };
  const reached = netSalesParts(report);
  const partLabels = { sales: t.reports.totalRevenue, returns: t.reports.lessReturns };
  return (
    <div className="flex flex-col gap-6">
      {limits.length > 0 && (
        <div className="text-sm font-semibold">
          {limits.map((line) => <p key={line}>{line}</p>)}
        </div>
      )}
      <Stats>
        <Stat
          title={t.returns.netSales}
          value={<bdi>{money(report.net_sales)}</bdi>}
          desc={reached.length > 0 && (
            <span className="flex flex-wrap gap-x-2 whitespace-normal">
              {reached.map(({ key, cents }) => (
                <span key={key}>{partLabels[key]} <bdi>{moneyCents(cents)}</bdi></span>
              ))}
            </span>
          )}
          tone="text-primary"
        />
      </Stats>

      <Stats>
        <Stat
          title={t.reports.totalRevenue}
          value={money(report.summary.total_sales)}
          desc={report.period_label === 'shift' ? t.reports.shift : t.presets[report.period_label]}
        />
        <Stat title={t.reports.totalOrders} value={report.summary.order_count} desc={`${t.reports.itemsSold}: ${report.summary.total_items_sold}`} />
        <Stat title={t.reports.averageOrder} value={money(report.summary.average_order)} tone="text-secondary" />
      </Stats>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        <Panel title={t.reports.paymentBreakdown} className="min-w-0">
          {reportLines(report).map(({ key, cents }) => (
            <Row key={key} label={lineLabels[key]} className="flex-wrap items-baseline">
              <bdi className="text-2xl tabular-nums">{moneyCents(cents)}</bdi>
            </Row>
          ))}
        </Panel>

        <Panel title={`${t.returns.count} (${report.returns.count})`} className="min-w-0">
          <Row label={t.returns.value}>{money(report.returns.total)}</Row>
          <Row label={t.returns.debtReduced}>{money(report.returns.debt_reduced)}</Row>
          <Row label={t.returns.cash}>{money(report.returns.cash)}</Row>
          <Row label={t.returns.card}>{money(report.returns.card)}</Row>
          {wireToCents(report.returns.other) > 0 && <Row label={t.returns.other}>{money(report.returns.other)}</Row>}
        </Panel>
      </div>

      <Panel title={t.reports.bestSellers}>
        {report.best_sellers.length === 0 ? (
          <p className="text-sm opacity-60">{emptyMessage('topItems', false)}</p>
        ) : (
          <TableBox>
            <table className="table table-zebra table-sm">
              <thead>
                <tr>
                  <th className="w-12">{t.reports.rank}</th>
                  <th>{t.tables.product}</th>
                  <th className="text-center">{t.reports.quantity}</th>
                  <th className="text-end">{t.reports.revenue}</th>
                </tr>
              </thead>
              <tbody>
                {report.best_sellers.map((item, idx) => (
                  <tr key={bestSellerKey(item)}>
                    <td>
                      <span className={`badge badge-sm font-bold ${RANK_TONE[idx] ?? 'badge-ghost'}`}>#{idx + 1}</span>
                    </td>
                    <td className="font-semibold">{variantLabel(item.product_name, item.variant_name)}</td>
                    <td className="text-center font-mono">{item.quantity_sold}</td>
                    <td className="text-end font-bold">{money(item.revenue)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>
        )}
      </Panel>

      <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2">
        <Panel title={<span className="text-error">{t.reports.cancelledInPeriod}</span>} className="min-w-0">
          <Stats>
            <Stat title={t.reports.totalOrders} value={report.cancelled.count} />
            <Stat title={t.reports.totalRevenue} value={money(report.cancelled.total)} tone="text-error" />
          </Stats>
        </Panel>

        <Panel className="min-w-0">
          <Row label={t.reports.manualDebts}>
            {report.manual_debts.count} ({money(report.manual_debts.total)})
          </Row>
        </Panel>
      </div>

      {report.by_cashier.length > 0 && (
        <Panel title={t.reports.byCashier}>
          <TableBox>
            <table className="table table-zebra table-sm">
              <thead>
                <tr>
                  <th>{t.reports.cashier}</th>
                  <th className="text-center">{t.reports.orders}</th>
                  <th className="text-end">{t.reports.sales}</th>
                  <th className="text-center">{t.reports.returnCount}</th>
                  <th className="text-end">{t.reports.returnsValue}</th>
                  <th className="text-end">{t.reports.cashTaken}</th>
                  <th className="text-end">{t.reports.cardTaken}</th>
                  <th className="text-end">{t.reports.cashRefunded}</th>
                  <th className="text-end">{t.reports.cardRefunded}</th>
                </tr>
              </thead>
              <tbody>
                {report.by_cashier.map((row, index) => (
                  <tr key={row.user_id ?? `removed-${index}`}>
                    <td className="font-semibold">{row.username ?? '—'}</td>
                    <td className="text-center font-mono">{row.order_count}</td>
                    <td className="text-end font-bold whitespace-nowrap">{money(row.total_sales)}</td>
                    <td className="text-center font-mono">{row.return_count}</td>
                    <td className="text-end whitespace-nowrap">{money(row.returns_total)}</td>
                    <td className="text-end whitespace-nowrap">{money(row.cash_taken)}</td>
                    <td className="text-end whitespace-nowrap">{money(row.card_taken)}</td>
                    <td className="text-end whitespace-nowrap">{money(row.cash_refunded)}</td>
                    <td className="text-end whitespace-nowrap">{money(row.card_refunded)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>
        </Panel>
      )}
    </div>
  );
}

export default function ReportsPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t } = useLanguage();
  const printing = useDocumentPrint();
  const { settings } = useShopSettings();
  const [period, setPeriod] = useState(DEFAULT_PERIOD);
  const [cashierId, setCashierId] = useState<Id | null>(null);
  const [shiftId, setShiftId] = useState<Id | null>(null);

  // One request for the figures and the paper, so they always cover the same thing.
  const requests = useMemo(() => reportRequests({ period, cashierId, shiftId }), [period, cashierId, shiftId]);
  const fetchReport = useCallback(async () => (
    requests && { requests, report: await api.getSalesReport(requests.params) }
  ), [requests]);
  const { data, loading, error, reload } = useLoad(fetchReport, null);
  const report = data?.requests === requests ? data.report : null;
  // The menus keep the last answer while a new report loads, so they do not blink.
  const cashiers = data?.report.cashiers ?? [];
  const fetchShifts = useCallback(() => api.allRegisterSessions(), []);
  const { data: shifts } = useLoad<RegisterSession[]>(fetchShifts, []);
  // A day with only debt payments, payments taken back or hand-made debts still has something to
  // show. Money collected and money taken back can add up to nothing, but a person did them.
  const hasData =
    !!report &&
    (report.summary.order_count > 0 || report.returns.count > 0 || report.cancelled.count > 0 ||
      wireToCents(report.collections.total) !== 0 || report.manual_debts.count > 0 ||
      report.by_cashier.length > 0);

  // A shift replaces the period, so choosing a period lets go of the shift.
  function choosePeriod(next: Period) {
    setPeriod(next);
    setShiftId(null);
  }

  return (
    <div className="flex flex-col gap-6">
      <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />
      <PageHeader
        title={t.nav.reports}
        desc={t.pageDescription.reports}
        actions={
          requests && !loading && !error && hasData && (
            <Button className="btn-primary btn-sm" loading={printing.isPrinting(requests.document)} onClick={() => void printing.print(requests.document)}>
              {t.reports.printReport}
            </Button>
          )
        }
      />

      <Panel>
        <PeriodFilter value={period} onChange={choosePeriod} unset={shiftId !== null} />
        <div className="divider my-0" />
        <div className="grid max-w-2xl grid-cols-1 items-end gap-4 sm:grid-cols-2">
          <Field label={t.reports.cashier}>
            <select
              className="select select-sm w-full"
              value={cashierId ?? ''}
              onChange={(e) => setCashierId(cashiers.find((person) => String(person.id) === e.target.value)?.id ?? null)}
            >
              <option value="">{t.reports.allCashiers}</option>
              {cashiers.map((person) => <option key={person.id} value={person.id}>{person.username}</option>)}
            </select>
          </Field>
          <Field label={t.reports.shift}>
            <select
              className="select select-sm w-full"
              value={shiftId ?? ''}
              onChange={(e) => setShiftId(shifts.find((shift) => String(shift.id) === e.target.value)?.id ?? null)}
            >
              <option value="">{t.reports.noShift}</option>
              {shifts.map((shift) => (
                <option key={shift.id} value={shift.id}>{shiftLabel(shift, settings.timeZone, t.reports.shiftOpen)}</option>
              ))}
            </select>
          </Field>
        </div>
      </Panel>

      {requests && (
        <Async loading={loading} error={error} onRetry={() => void reload()} empty={!hasData} emptyText={t.reports.noData} rows={6}>
          {report && <ReportBody report={report} />}
        </Async>
      )}

      {requests && !loading && !error && hasData && (
        <Panel title={t.printing.preview}>
          <DocumentPreview input={requests.document} />
        </Panel>
      )}
    </div>
  );
}
