import { useCallback, useState } from 'react';
import { api, variantLabel, type SalesReport } from '../api/client';
import ReportPreview from '../components/ReportPreview';
import { Async, PageHeader, Panel, PeriodFilter, Row, Stat, Stats } from '../components/ui';
import { useLoad, useShopSettings } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { formatMoney } from '../utils/format';
import { DEFAULT_PERIOD, periodParams } from '../utils/period';

const RANK_TONE = ['badge-primary', 'badge-secondary'];

function ReportBody({ report }: { report: SalesReport }) {
  const { t, lang, currency } = useLanguage();
  const money = (v: string | number) => formatMoney(v, lang, currency);
  const totalNum = Number.parseFloat(report.summary.total_sales) || 1;
  return (
    <div className="flex flex-col gap-6">
      <Stats>
        <Stat title={t.reports.totalRevenue} value={money(report.summary.total_sales)} desc={report.period_label} tone="text-primary" />
        <Stat title={t.reports.totalOrders} value={report.summary.order_count} desc={`${t.reports.itemsSold}: ${report.summary.total_items_sold}`} />
        <Stat title={t.reports.averageOrder} value={money(report.summary.average_order)} tone="text-secondary" />
        <Stat
          title={t.reports.itemsSold}
          value={report.summary.total_items_sold}
          tone="text-accent"
          desc={<span className={report.cancelled.count > 0 ? 'text-error' : ''}>{report.cancelled.count} {t.status.cancelled}</span>}
        />
      </Stats>

      <Panel title={t.reports.bestSellers}>
        {report.best_sellers.length === 0 ? (
          <p className="text-sm opacity-60">{t.reports.noData}</p>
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

      <div className="grid grid-cols-1 gap-6 md:grid-cols-2">
        <Panel title={t.reports.paymentBreakdown}>
          {Object.entries(report.by_method).map(([method, amount]) => {
            const pct = Math.round((Number.parseFloat(amount) / totalNum) * 100);
            return (
              <div key={method} className="flex flex-col gap-2">
                <Row label={t.status[method as keyof typeof t.status] ?? method}>
                  {money(amount)} ({pct}%)
                </Row>
                <progress className="progress progress-primary w-full" value={pct} max="100" />
              </div>
            );
          })}
        </Panel>

        <Panel title={<span className="text-error">{t.reports.cancelledOrders}</span>}>
          <p className="text-xs leading-relaxed opacity-70">{t.reports.cancelledNotice}</p>
          <Stats>
            <Stat title={t.reports.totalOrders} value={report.cancelled.count} />
            <Stat title={t.reports.totalRevenue} value={money(report.cancelled.total)} tone="text-error" />
          </Stats>
        </Panel>
      </div>
    </div>
  );
}

export default function ReportsPage() {
  const { t } = useLanguage();
  const settings = useShopSettings();
  const [period, setPeriod] = useState(DEFAULT_PERIOD);

  const fetchReport = useCallback(() => api.getSalesReport(periodParams(period)), [period]);
  const { data: report, loading, error, reload } = useLoad<SalesReport | null>(fetchReport, null);
  const hasData = !!report && report.summary.order_count > 0;

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={t.nav.reports}
        desc={t.pageDescription.reports}
        actions={
          hasData && (
            <button type="button" className="btn btn-primary btn-sm" onClick={() => window.print()}>
              {t.reports.printReport}
            </button>
          )
        }
      />

      <Panel>
        <PeriodFilter value={period} onChange={setPeriod} notice={t.reports.customEmptyNotice} />
      </Panel>

      <Async loading={loading} error={error} onRetry={() => void reload()} empty={!hasData} emptyText={t.reports.noData} rows={6}>
        {report && <ReportBody report={report} />}
      </Async>

      {report && (
        <div className="hidden print:block">
          <ReportPreview
            report={report}
            shopName={settings.shop_name || t.appName}
            header={settings.receipt_header ?? ''}
            footer={settings.receipt_footer ?? ''}
          />
        </div>
      )}
    </div>
  );
}
