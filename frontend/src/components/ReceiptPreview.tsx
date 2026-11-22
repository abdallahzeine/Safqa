import { useLanguage } from '../i18n/useLanguage';
import { variantLabel, type Sale } from '../api/client';
import { formatDateTime, formatMoney } from '../utils/format';

interface ReceiptPreviewProps {
  sale: Sale;
  shopName: string;
  header: string;
  footer: string;
  width?: number;
  /** Backend-composed thermal text (`GET/POST /sales/:id/print/` → `receipt`). */
  receipt?: string | null;
  /** Ephemeral checkout name for the just-completed sale (sale-05).
   * Sales stay unlinked (no customer FK by design); this only echoes the
   * debt name typed at checkout on the screen preview, blank = omitted. */
  customerName?: string | null;
}

/** Simple receipt for screen preview and printing — text + gap only, no fixed sizes. */
export default function ReceiptPreview({ sale, shopName, header, footer, receipt, customerName }: ReceiptPreviewProps) {
  const { t, lang, currency } = useLanguage();
  const title = header || shopName;
  const customer = (customerName ?? '').trim();

  // Plain text receipt path without size limits, paddings, or margins
  if (receipt) {
    return (
      <pre
        className="print-area w-fit font-mono text-xs leading-relaxed whitespace-pre-wrap text-center"
      >
        {receipt}
      </pre>
    );
  }

  return (
    <article className="print-area w-fit font-mono flex flex-col gap-2 text-center">
      <div className="flex flex-col gap-1 text-center">
        <div className="text-lg font-bold">{title}</div>
        <div className="text-xs">
          #{sale.order_number} · {formatDateTime(sale.occurred_at, lang)}
        </div>
        {sale.is_cancelled && (
          <div className="text-sm font-bold">*** {t.status.cancelled.toUpperCase()} ***</div>
        )}
        {customer && (
          <div className="text-xs">
            {t.tables.customer}: {customer}
          </div>
        )}
      </div>

      <div className="border-t border-dotted" />

      <div className="flex flex-col gap-1 text-center">
        <div className="flex justify-between gap-2 text-xs font-bold">
          <span>{t.tables.product}</span>
          <span>{t.tables.quantity}</span>
          <span className="text-center">{t.tables.price}</span>
        </div>
        {sale.items.map((item) => (
          <div key={item.id} className="flex flex-col gap-1">
            <div className="flex justify-between gap-2 text-sm">
              <span>{variantLabel(item.product_name, item.variant_name)}</span>
              <span>{item.quantity}</span>
              <span className="text-center font-bold">
                {formatMoney(item.line_total, lang, currency)}
              </span>
            </div>
            <div className="text-xs opacity-70">
              {item.quantity} × {formatMoney(item.unit_price, lang, currency)}
            </div>
          </div>
        ))}
      </div>

      <div className="border-t border-dotted" />

      <div className="flex flex-col gap-1">
        <div className="flex justify-between gap-2 text-base font-bold">
          <span>{t.sales.total}</span>
          <span>{formatMoney(sale.total, lang, currency)}</span>
        </div>
        <div className="flex justify-between gap-2 text-sm">
          <span>
            {t.tables.paid} ({t.status[sale.method as keyof typeof t.status] || sale.method})
          </span>
          <span>{formatMoney(sale.amount_paid, lang, currency)}</span>
        </div>
        {Number.parseFloat(sale.remaining) > 0 && (
          <div className="flex justify-between gap-2 text-sm">
            <span>{t.tables.remaining}</span>
            <span>{formatMoney(sale.remaining, lang, currency)}</span>
          </div>
        )}
      </div>

      {(sale.notes ?? '').trim() && (
        <>
          <div className="border-t border-dotted" />
          <div className="text-xs text-center whitespace-pre-wrap">
            {(sale.notes ?? '').trim()}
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
