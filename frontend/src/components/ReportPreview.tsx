import { useLanguage } from '../i18n/useLanguage';
import { variantLabel, type SalesReport } from '../api/client';
import { formatDateTime, formatMoney } from '../utils/format';

interface ReportPreviewProps {
  report: SalesReport;
  shopName: string;
  header: string;
  footer: string;
  width?: number;
  /** Backend-composed thermal text (`/reports/sales_receipt/` → `receipt`). */
  receipt?: string | null;
}

/** Simple report for screen preview and printing — text + gap only, no fixed sizes. */
export default function ReportPreview({ report, shopName, header, footer, receipt }: ReportPreviewProps) {
  const { t, lang, dir, currency } = useLanguage();
  const title = header || shopName;

  // Plain text report path without size limits, paddings, or margins
  if (receipt) {
    return (
      <pre
        dir="ltr"
        className="print-area w-fit font-mono text-xs leading-relaxed whitespace-pre-wrap"
      >
        {receipt}
      </pre>
    );
  }

  return (
    <article className="print-area w-fit font-mono flex flex-col gap-2 text-center" dir={dir}>
      <div className="flex flex-col gap-1 text-center">
        <div className="text-lg font-bold">{title}</div>
        <div className="text-sm">{t.reports.reportTitle}</div>
        <div className="text-xs">
          {report.period_label} · {formatDateTime(new Date().toISOString(), lang)}
        </div>
      </div>

      <div className="border-t border-dotted" />

      <div className="flex flex-col gap-1">
        <div className="flex justify-between gap-2 text-base font-bold">
          <span>{t.reports.totalRevenue}</span>
          <span>{formatMoney(report.summary.total_sales, lang, currency)}</span>
        </div>
        <div className="flex justify-between gap-2 text-sm">
          <span>{t.reports.totalOrders}</span>
          <span>{report.summary.order_count}</span>
        </div>
        <div className="flex justify-between gap-2 text-sm">
          <span>{t.reports.averageOrder}</span>
          <span>{formatMoney(report.summary.average_order, lang, currency)}</span>
        </div>
        <div className="flex justify-between gap-2 text-sm">
          <span>{t.reports.itemsSold}</span>
          <span>{report.summary.total_items_sold}</span>
        </div>
        {report.cancelled.count > 0 && (
          <div className="flex justify-between gap-2 text-sm">
            <span>{t.reports.cancelledOrders}</span>
            <span>
              {report.cancelled.count} ({formatMoney(report.cancelled.total, lang, currency)})
            </span>
          </div>
        )}
      </div>

      {report.best_sellers.length > 0 && (
        <>
          <div className="border-t border-dotted" />
          <div className="flex flex-col gap-1">
            <div className="text-sm font-bold text-center">{t.reports.bestSellers}</div>
            {report.best_sellers.slice(0, 5).map((item, idx) => (
              <div key={item.variant_id ?? item.product_id} className="flex justify-between gap-2 text-sm">
                <span className="text-start">
                  {idx + 1}. {variantLabel(item.product_name, item.variant_name)} ({item.quantity_sold})
                </span>
                <span className="text-end font-bold">
                  {formatMoney(item.revenue, lang, currency)}
                </span>
              </div>
            ))}
          </div>
        </>
      )}

      {Object.keys(report.by_method).length > 0 && (
        <>
          <div className="border-t border-dotted" />
          <div className="flex flex-col gap-1">
            <div className="text-sm font-bold text-center">{t.reports.paymentBreakdown}</div>
            {Object.entries(report.by_method).map(([method, amount]) => {
              const localizedMethod =
                method === 'cash'
                  ? t.status.cash
                  : method === 'card'
                    ? t.status.card
                    : t.status.other;
              return (
                <div key={method} className="flex justify-between gap-2 text-sm">
                  <span>{localizedMethod}</span>
                  <span>{formatMoney(amount, lang, currency)}</span>
                </div>
              );
            })}
          </div>
        </>
      )}

      {footer && (
        <>
          <div className="border-t border-dotted" />
          <div className="text-xs text-center">{footer}</div>
        </>
      )}
    </article>
  );
}
