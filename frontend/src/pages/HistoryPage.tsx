import { useCallback, useMemo, useState } from 'react';
import { api, apiErrorMessage, variantLabel, type Sale, type SaleListParams } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import ReceiptPreview from '../components/ReceiptPreview';
import { useToast } from '../components/Toast';
import { Async, Badge, Button, Field, Modal, PageHeader, Panel, PeriodFilter, Row, Stat, Stats, TableBox } from '../components/ui';
import { useDebounced, useLoad, useShopSettings } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { formatDateTime, formatMoney } from '../utils/format';
import { DEFAULT_PERIOD, periodParams } from '../utils/period';
import { sumAmounts } from '../utils/saleMath';

export default function HistoryPage() {
  const { t, lang, currency } = useLanguage();
  const { isAdmin } = useAuth();
  const { pushError } = useToast();
  const settings = useShopSettings();
  const money = (v: string | number) => formatMoney(v, lang, currency);
  const label = (code: string) => t.status[code as keyof typeof t.status] || code;

  const [period, setPeriod] = useState(DEFAULT_PERIOD);
  const [statusFilter, setStatusFilter] = useState('all');
  const [methodFilter, setMethodFilter] = useState('all');
  const [searchQuery, setSearchQuery] = useState('');
  const debouncedSearch = useDebounced(searchQuery.trim());

  const [selectedSale, setSelectedSale] = useState<Sale | null>(null);
  const [reprintSale, setReprintSale] = useState<Sale | null>(null);
  const [cancelTarget, setCancelTarget] = useState<Sale | null>(null);
  const [cancelling, setCancelling] = useState(false);

  const fetchSales = useCallback(() => {
    const params: SaleListParams = { ...periodParams(period) };
    if (statusFilter === 'cancelled') params.is_cancelled = true;
    else if (statusFilter !== 'all') {
      params.status = statusFilter;
      params.is_cancelled = false;
    }
    if (debouncedSearch) params.search = debouncedSearch;
    if (methodFilter !== 'all') params.method = methodFilter;
    // hist-01: aggregate summary over full queryset, not first 50 rows.
    return api.allSales(params);
  }, [period, statusFilter, methodFilter, debouncedSearch]);
  const { data: sales, loading, error, reload } = useLoad<Sale[]>(fetchSales, []);

  const activeSales = useMemo(() => sales.filter((s) => !s.is_cancelled), [sales]);
  const totalRevenue = useMemo(() => sumAmounts(activeSales.map((s) => Number.parseFloat(s.total))), [activeSales]);

  const cashierOf = (sale: Sale) => sale.created_by_username || (sale.created_by != null ? `#${sale.created_by}` : '—');

  function clearFilters() {
    setPeriod(DEFAULT_PERIOD);
    setStatusFilter('all');
    setMethodFilter('all');
    setSearchQuery('');
  }

  async function handleConfirmCancel() {
    if (!cancelTarget || cancelTarget.is_cancelled) return;
    setCancelling(true);
    try {
      await api.cancelSale(cancelTarget.id);
      setSelectedSale((s) => (s?.id === cancelTarget.id ? { ...s, is_cancelled: true } : s));
      setCancelTarget(null);
      await reload();
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
    } finally {
      setCancelling(false);
    }
  }

  const cancelButton = (sale: Sale, size: string) =>
    !sale.is_cancelled &&
    isAdmin && (
      <button type="button" className={`btn btn-error btn-outline ${size}`} onClick={() => setCancelTarget(sale)}>
        {t.actions.cancelSale}
      </button>
    );

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t.historyPage.title} desc={t.pageDescription.history} />

      <Panel>
        <PeriodFilter value={period} onChange={setPeriod} />
        <div className="grid grid-cols-1 items-end gap-4 border-t border-base-300 pt-2 sm:grid-cols-2 md:grid-cols-4">
          <Field label={t.tables.status}>
            <select className="select select-sm w-full" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)}>
              <option value="all">{t.historyPage.allStatuses}</option>
              <option value="paid">{t.status.paid}</option>
              <option value="partial">{t.status.partial}</option>
              <option value="debt">{t.status.debt}</option>
              <option value="cancelled">{t.status.cancelled}</option>
            </select>
          </Field>
          <Field label={t.forms.method}>
            <select className="select select-sm w-full" value={methodFilter} onChange={(e) => setMethodFilter(e.target.value)}>
              <option value="all">{t.payments.allMethods}</option>
              <option value="cash">{t.status.cash}</option>
              <option value="card">{t.status.card}</option>
              <option value="other">{t.status.other}</option>
            </select>
          </Field>
          <Field label={t.common.search}>
            <input
              type="search"
              className="input input-sm w-full"
              placeholder={t.historyPage.searchPlaceholder}
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />
          </Field>
          <button type="button" className="btn btn-ghost btn-sm justify-self-end" onClick={clearFilters}>
            {t.actions.clearFilters}
          </button>
        </div>
      </Panel>

      <Stats>
        <Stat title={t.dashboard.totalOrders} value={activeSales.length} />
        <Stat title={t.dashboard.totalRevenue} value={money(totalRevenue)} tone="text-primary" />
      </Stats>

      <Async loading={loading} error={error} onRetry={() => void reload()} empty={sales.length === 0} emptyText={t.historyPage.noSales} rows={6}>
        <TableBox>
          <table className="table table-zebra">
            <thead>
              <tr>
                <th>{t.tables.order}</th>
                <th>{t.tables.date}</th>
                <th>{t.historyPage.itemsCount.replace('{count}', '')}</th>
                <th>{t.tables.total}</th>
                <th>{t.tables.status}</th>
                <th>{t.tables.method}</th>
                <th>{t.historyPage.cashier}</th>
                <th className="text-end">{t.tables.actions}</th>
              </tr>
            </thead>
            <tbody>
              {sales.map((sale) => (
                <tr key={sale.id} className={sale.is_cancelled ? 'opacity-60' : ''}>
                  <td className="font-mono font-bold">
                    <span className={sale.is_cancelled ? 'text-error line-through' : ''}>#{sale.order_number}</span>
                  </td>
                  <td className="text-xs">{formatDateTime(sale.occurred_at, lang)}</td>
                  <td>{sale.items.length}</td>
                  <td className="font-bold">{money(sale.total)}</td>
                  <td>
                    {sale.is_cancelled ? (
                      <Badge code="cancelled">{t.status.cancelled}</Badge>
                    ) : (
                      <Badge code={sale.status}>{label(sale.status)}</Badge>
                    )}
                  </td>
                  <td>
                    <Badge code={sale.method}>{label(sale.method)}</Badge>
                  </td>
                  <td className="text-xs">{cashierOf(sale)}</td>
                  <td>
                    <div className="flex justify-end gap-2">
                      <button type="button" className="btn btn-xs" onClick={() => setSelectedSale(sale)}>
                        {t.common.view}
                      </button>
                      <button type="button" className="btn btn-primary btn-xs" onClick={() => setReprintSale(sale)}>
                        {t.common.print}
                      </button>
                      {cancelButton(sale, 'btn-xs')}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableBox>
      </Async>

      {selectedSale && (
        <Modal
          title={
            <>
              <span>
                {t.historyPage.detailsTitle} #{selectedSale.order_number}
              </span>
              <Badge code={selectedSale.is_cancelled ? 'cancelled' : selectedSale.status} className="">
                {selectedSale.is_cancelled ? t.status.cancelled : label(selectedSale.status)}
              </Badge>
            </>
          }
          onClose={() => setSelectedSale(null)}
          className="max-w-lg"
          actions={
            <>
              {cancelButton(selectedSale, 'btn-sm')}
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => {
                  setReprintSale(selectedSale);
                  setSelectedSale(null);
                }}
              >
                {t.historyPage.reprintReceipt}
              </button>
              <button type="button" className="btn btn-sm" onClick={() => setSelectedSale(null)}>
                {t.common.close}
              </button>
            </>
          }
        >
          {selectedSale.is_cancelled && (
            <div role="alert" className="alert alert-error alert-soft mt-4 py-2 text-xs">
              {t.historyPage.cancelledBanner}
            </div>
          )}
          <p className="mt-2 text-xs opacity-70">
            {formatDateTime(selectedSale.occurred_at, lang)} · {t.historyPage.cashier}: {cashierOf(selectedSale)}
          </p>

          <div className="divider" />
          <h4 className="mb-3 text-sm font-semibold">{t.historyPage.itemsInSale}</h4>
          <TableBox>
            <table className="table table-xs">
              <thead>
                <tr>
                  <th>{t.tables.product}</th>
                  <th>{t.tables.price}</th>
                  <th>{t.tables.quantity}</th>
                  <th className="text-end">{t.tables.total}</th>
                </tr>
              </thead>
              <tbody>
                {selectedSale.items.map((item) => (
                  <tr key={`${item.variant ?? item.product}-${item.id}`}>
                    <td className="font-medium">{variantLabel(item.product_name, item.variant_name)}</td>
                    <td>{money(item.unit_price)}</td>
                    <td>{item.quantity}</td>
                    <td className="text-end font-semibold">{money(item.line_total)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>

          <div className="divider" />
          <div className="flex flex-col gap-2 text-sm">
            <Row label={t.sales.total} className="text-base">
              {money(selectedSale.total)}
            </Row>
            <Row label={`${t.tables.paid} (${label(selectedSale.method)})`}>{money(selectedSale.amount_paid)}</Row>
            {Number.parseFloat(selectedSale.remaining) > 0 && (
              <Row label={t.tables.remaining} className="text-warning">
                {money(selectedSale.remaining)}
              </Row>
            )}
          </div>
          {(selectedSale.notes ?? '').trim() && (
            <p className="mt-3 rounded-box bg-base-200 p-3 text-xs whitespace-pre-wrap">{(selectedSale.notes ?? '').trim()}</p>
          )}
        </Modal>
      )}

      {cancelTarget && (
        <Modal
          title={`${t.actions.cancelSale} #${cancelTarget.order_number}`}
          onClose={() => setCancelTarget(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={cancelling} onClick={() => setCancelTarget(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error btn-sm" loading={cancelling} onClick={() => void handleConfirmCancel()}>
                {t.common.confirm}
              </Button>
            </>
          }
        >
          <p className="py-3 text-sm opacity-70">{t.messages.cancelSaleConfirm}</p>
        </Modal>
      )}

      {reprintSale && (
        <Modal
          title={`${t.receipt.title} #${reprintSale.order_number}`}
          onClose={() => setReprintSale(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-primary btn-sm" onClick={() => window.print()}>
                {t.common.print}
              </button>
              <button type="button" className="btn btn-sm" onClick={() => setReprintSale(null)}>
                {t.common.close}
              </button>
            </>
          }
        >
          <div className="mt-3">
            <ReceiptPreview
              sale={reprintSale}
              shopName={settings.shop_name || t.appName}
              header={settings.receipt_header ?? ''}
              footer={settings.receipt_footer ?? ''}
            />
          </div>
        </Modal>
      )}
    </div>
  );
}
