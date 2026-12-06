import { useCallback, useMemo, useState } from 'react';
import { api, variantLabel, type SalesReport } from '../api/client';
import type { DocumentRequest } from '../api/contracts';
import { DocumentPreview } from '../components/DocView';
import { PeriodFilter } from '../components/PeriodFilter';
import PrintWarning from '../components/PrintWarning';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Button, PageHeader, Panel, Row, Stat, Stats } from '../components/ui';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { localOffsetMinutes } from '../utils/dates';
import { formatCents, formatMoney } from '../utils/format';
import { wireToCents } from '../utils/money';
import { DEFAULT_PERIOD, periodParams } from '../utils/period';
import { reportLines } from '../utils/reportLines';

const RANK_TONE = ['badge-primary', 'badge-secondary'];

function ReportBody({ report }: { report: SalesReport }) {
  const { t, lang, currency } = useLanguage();
  const emptyMessage = useEmptyText();
  const money = (v: string) => formatMoney(v, lang, currency);
  const lineLabels = {
    cash: t.status.cash,
    card: t.status.card,
    other: t.status.other,
    later: t.reports.payLater,
    collected: t.reports.collectedFromDebts,
  };
  return (
    <div className="flex flex-col gap-6">
      <Stats>
        <Stat title={t.reports.totalRevenue} value={money(report.summary.total_sales)} desc={t.presets[report.period_label]} tone="text-primary" />
        <Stat title={t.reports.totalOrders} value={report.summary.order_count} desc={`${t.reports.itemsSold}: ${report.summary.total_items_sold}`} />
        <Stat title={t.reports.averageOrder} value={money(report.summary.average_order)} tone="text-secondary" />
      </Stats>

      <Panel title={t.reports.paymentBreakdown}>
        {reportLines(report).map(({ key, cents }) => (
          <Row key={key} label={lineLabels[key]} className="flex-wrap items-baseline">
            <bdi className="text-2xl tabular-nums">{formatCents(cents, lang, currency)}</bdi>
          </Row>
        ))}
      </Panel>

      <Panel title={`${t.returns.count} (${report.returns.count})`}>
        <Row label={t.returns.value}>{money(report.returns.total)}</Row>
        <Row label={t.returns.debtReduced}>{money(report.returns.debt_reduced)}</Row>
        <Row label={t.returns.cash}>{money(report.returns.cash)}</Row>
        <Row label={t.returns.card}>{money(report.returns.card)}</Row>
        {wireToCents(report.returns.other) > 0 && <Row label={t.returns.other}>{money(report.returns.other)}</Row>}
        <Row label={t.returns.netSales}>{money(report.net_sales)}</Row>
      </Panel>

      <Panel title={t.reports.bestSellers}>
        {report.best_sellers.length === 0 ? (
          <p className="text-sm opacity-60">{emptyMessage('topItems', false)}</p>
        ) : (
          <div className="overflow-x-auto">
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
                  <tr key={item.variant_id ?? item.product_id}>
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
          </div>
        )}
      </Panel>

      <Panel title={<span className="text-error">{t.reports.cancelledOrders}</span>}>
        <Stats>
          <Stat title={t.reports.totalOrders} value={report.cancelled.count} />
          <Stat title={t.reports.totalRevenue} value={money(report.cancelled.total)} tone="text-error" />
        </Stats>
      </Panel>

      <Panel>
        <Row label={t.reports.manualDebts}>
          {report.manual_debts.count} ({money(report.manual_debts.total)})
        </Row>
      </Panel>
    </div>
  );
}

export default function ReportsPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t } = useLanguage();
  const printing = useDocumentPrint();
  const [period, setPeriod] = useState(DEFAULT_PERIOD);
  const offsetMinutes = localOffsetMinutes();

  const dateParams = useMemo(() => periodParams(period), [period]);
  const reportInput = useMemo((): DocumentRequest | null => (
    dateParams && { kind: 'report', ...dateParams, utc_offset_minutes: offsetMinutes }
  ), [dateParams, offsetMinutes]);
  const fetchReport = useCallback(async () => (
    dateParams && { dateParams, report: await api.getSalesReport(dateParams) }
  ), [dateParams]);
  const { data, loading, error, reload } = useLoad(fetchReport, null);
  const report = data?.dateParams === dateParams ? data.report : null;
  // A day with only debt payments or hand-made debts still has something to show.
  const hasData =
    !!report &&
    (report.summary.order_count > 0 || report.returns.count > 0 || report.cancelled.count > 0 ||
      wireToCents(report.collections.total) > 0 || report.manual_debts.count > 0);

  return (
    <div className="flex flex-col gap-6">
      <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />
      <PageHeader
        title={t.nav.reports}
        desc={t.pageDescription.reports}
        actions={
          reportInput && !loading && !error && hasData && (
            <Button className="btn-primary btn-sm" loading={printing.isPrinting(reportInput)} onClick={() => void printing.print(reportInput)}>
              {t.reports.printReport}
            </Button>
          )
        }
      />

      <Panel>
        <PeriodFilter value={period} onChange={setPeriod} />
      </Panel>

      {dateParams && (
        <Async loading={loading} error={error} onRetry={() => void reload()} empty={!hasData} emptyText={t.reports.noData} rows={6}>
          {report && <ReportBody report={report} />}
        </Async>
      )}

      {reportInput && !loading && !error && hasData && (
        <Panel title={t.printing.preview}>
          <DocumentPreview input={reportInput} />
        </Panel>
      )}
    </div>
  );
}
