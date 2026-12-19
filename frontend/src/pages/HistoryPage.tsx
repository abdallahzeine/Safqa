import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { runWithRecovery } from '../api/runWithRecovery';
import { api, apiErrorCode, errorMessage, variantLabel, type Sale, type SalesPage } from '../api/client';
import type { CommandInput, DocumentRequest } from '../api/contracts';
import { useAuth } from '../auth/AuthContext';
import { usePending } from '../components/PendingBanner';
import { SalePaidRows } from '../components/SalePaidRows';
import { SaleReturnDialog } from '../components/SaleReturnDialog';
import { DocumentPreview } from '../components/DocView';
import { PeriodFilter } from '../components/PeriodFilter';
import PrintWarning from '../components/PrintWarning';
import { useBanner } from '../components/useBanner';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Badge, Button, Field, Modal, PageHeader, Panel, Row, Stat, Stats, TableBox } from '../components/ui';
import { useDebounced, usePagedLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { remainingItems } from '../utils/returnAmounts';
import { formatDateTime } from '../utils/dates';
import { formatCents, formatMoney } from '../utils/format';
import { wireToCents } from '../utils/money';
import { DEFAULT_PERIOD, periodParams } from '../utils/period';
import { returnedCents, saleKind } from '../utils/saleKind';
import { salesRequest, type SaleKind } from '../utils/salesRequest';

// What a custom range that is not finished yet asks for: nothing.
const NO_SALES: SalesPage = { rows: [], next_offset: null, summary: null };

export default function HistoryPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, lang, currency } = useLanguage();
  const { settings } = useShopSettings();
  const { isAdmin, recorder } = useAuth();
  const { ready, waiting, check } = usePending();
  const { clearError } = useBanner();
  const emptyMessage = useEmptyText();
  const printing = useDocumentPrint();
  const money = (v: string) => formatMoney(v, lang, currency);
  const kindLabel = (sale: Sale) => t.historyPage.kind[saleKind(sale)];

  const [period, setPeriod] = useState(DEFAULT_PERIOD);
  const [saleFilter, setSaleFilter] = useState<SaleKind>('all');
  const [searchQuery, setSearchQuery] = useState('');
  const debouncedSearch = useDebounced(searchQuery.trim());

  const [selectedSale, setSelectedSale] = useState<Sale | null>(null);
  const [receipt, setReceipt] = useState<{ orderNumber: number; input: DocumentRequest } | null>(null);

  function openReceipt(sale: Sale) {
    setReceipt({
      orderNumber: sale.order_number,
      input: { kind: 'receipt', id: sale.id },
    });
  }

  const printWarning = <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />;
  const [adjustment, setAdjustment] = useState<{ sale: Sale; cancel: boolean } | null>(null);
  const [saving, setSaving] = useState(false);
  const [adjustmentError, setAdjustmentError] = useState<string | null>(null);

  const dateParams = useMemo(() => periodParams(period), [period]);
  // "Today" is where the page starts, not something the person chose. Anything "Clear filters" would undo counts as a filter.
  const filterOn = debouncedSearch !== '' || saleFilter !== 'all' || period.preset !== DEFAULT_PERIOD.preset;
  const fetchSales = useCallback((offset: number) => {
    const request = salesRequest(dateParams, saleFilter, debouncedSearch, offset);
    return request ? api.salesPage(request) : Promise.resolve(NO_SALES);
  }, [dateParams, saleFilter, debouncedSearch]);
  const { rows: sales, first, nextOffset, loading, loadingMore, error, loadMore, reload } = usePagedLoad<Sale, SalesPage>(fetchSales);
  // The summary figures cover the whole period and filters, so they come with the first page and stay while more rows load.
  const summary = first?.summary ?? null;

  const pendingReturnReferences = waiting
    .filter(({ operation }) => operation.command === 'sale_return' || operation.command === 'sale_cancel')
    .map(({ operation }) => operation.input.client_reference).join(',');
  const previousPending = useRef(pendingReturnReferences);
  useEffect(() => {
    const changed = previousPending.current !== pendingReturnReferences;
    previousPending.current = pendingReturnReferences;
    // A retry in the shared pending banner can change the returnable quantities.
    if (changed) void reload();
  }, [pendingReturnReferences, reload]);

  const cashierOf = (sale: Sale) => sale.created_by_username || (sale.created_by != null ? `\u2066#${sale.created_by}\u2069` : '—');

  function clearFilters() {
    setPeriod(DEFAULT_PERIOD);
    setSaleFilter('all');
    setSearchQuery('');
  }

  const fullyReturned = (sale: Sale) => sale.returns.length > 0 && remainingItems(sale).every(item => item.available === 0);

  function startAdjustment(sale: Sale, cancel: boolean) {
    clearError();
    setAdjustmentError(null);
    setAdjustment({ sale, cancel });
  }

  async function submitAdjustment(
    fields: Pick<CommandInput<'sale_cancel'>, 'reason' | 'refund_cash'>,
    lines: CommandInput<'sale_return'>['lines'],
  ) {
    if (!adjustment || !recorder || saving) return;
    setSaving(true);
    setAdjustmentError(null);
    const input = { ...fields, id: adjustment.sale.id, client_reference: crypto.randomUUID() };
    try {
      const outcome = adjustment.cancel
        ? await runWithRecovery(recorder, 'sale_cancel', input)
        : await runWithRecovery(recorder, 'sale_return', { ...input, lines });
      if (outcome.state === 'saved') {
        const sale = outcome.result.sale;
        setSelectedSale(sale);
      } else {
        setSelectedSale(null);
        await check();
      }
      setAdjustment(null);
      await reload();
    } catch (err) {
      setAdjustmentError(apiErrorCode(err) === 'register_required' ? t.historyPage.cancelNeedsDrawer : errorMessage(err, t));
    } finally {
      setSaving(false);
    }
  }

  const canAdjust = (sale: Sale) => isAdmin && !sale.is_cancelled && !fullyReturned(sale);
  const adjustmentPending = (sale: Sale) => saving || loading || !ready || waiting.some(({ operation }) =>
    (operation.command === 'sale_return' || operation.command === 'sale_cancel') && operation.input.id === sale.id);
  const cancelButton = (sale: Sale, classes: string) => canAdjust(sale) && (
    <Button className={classes} disabled={adjustmentPending(sale)} onClick={() => startAdjustment(sale, true)}>
      {t.actions.cancelSale}
    </Button>
  );

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t.historyPage.title} desc={t.pageDescription.history} />
      {!receipt && printWarning}

      <Panel>
        <PeriodFilter value={period} onChange={setPeriod} />
        <div className="divider my-0" />
        <div className="flex flex-wrap items-end gap-4">
          <Field label={t.forms.method} className="w-full py-0 sm:w-48">
            <select className="select select-sm w-full" value={saleFilter} onChange={(e) => setSaleFilter(e.target.value as SaleKind)}>
              <option value="all">{t.historyPage.allKinds}</option>
              <option value="cash">{t.historyPage.kind.cash}</option>
              <option value="card">{t.historyPage.kind.card}</option>
              <option value="later">{t.historyPage.kind.later}</option>
              <option value="part">{t.historyPage.kind.part}</option>
              <option value="paid_off">{t.historyPage.kind.paid_off}</option>
              <option value="cancelled">{t.status.cancelled}</option>
            </select>
          </Field>
          <Field label={t.common.search} className="w-full py-0 sm:w-72">
            <input
              type="search"
              className="input input-sm w-full"
              placeholder={t.historyPage.searchPlaceholder}
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />
          </Field>
          <button type="button" className="btn btn-ghost btn-sm ms-auto" onClick={clearFilters}>
            {t.actions.clearFilters}
          </button>
        </div>
      </Panel>

      {/* The totals are the owner's: a cashier counting the drawer blind could add the cash ones to the float, so the server sends her none and the strip is not drawn. */}
      {dateParams && isAdmin && (
        <Stats>
          {/* Counted as Reports counts the same dates: a return or a cancel counts on the day it was made, and a sale made and cancelled in these dates is only a cancelled order. */}
          <Stat title={t.dashboard.totalOrders} value={summary ? summary.order_count : '—'} />
          <Stat
            title={t.historyPage.salesTotal}
            value={summary ? money(summary.total_sales) : '—'}
            tone={summary && wireToCents(summary.returned_total) > 0 ? '' : 'text-primary'}
          />
          {summary && wireToCents(summary.returned_total) > 0 && (
            <>
              <Stat title={t.returns.count} value={money(summary.returned_total)} tone="text-warning" />
              <Stat
                title={t.returns.netSales}
                value={money(summary.net_sales)}
                tone={wireToCents(summary.net_sales) < 0 ? 'text-error' : 'text-primary'}
              />
            </>
          )}
          {summary && summary.cancelled.count > 0 && (
            <Stat title={t.reports.cancelledInPeriod} value={summary.cancelled.count} desc={money(summary.cancelled.total)} tone="text-error" />
          )}
        </Stats>
      )}

      {dateParams && <Async loading={loading} error={error} onRetry={() => void reload()} empty={sales.length === 0} emptyText={emptyMessage('history', filterOn)} rows={6}>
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
              {sales.map((sale) => {
                const returned = sale.is_cancelled ? 0 : returnedCents(sale);
                return (
                  <tr key={sale.id} className={sale.is_cancelled ? 'opacity-60' : ''}>
                    <td className="font-mono font-bold">
                      <span className={sale.is_cancelled ? 'text-error line-through' : ''}>#{sale.order_number}</span>
                    </td>
                    <td className="text-xs"><bdi dir="ltr">{formatDateTime(sale.occurred_at, settings.timeZone)}</bdi></td>
                    <td>{sale.items.length}</td>
                    <td className="font-bold">
                      <div>{money(sale.total)}</div>
                      {returned > 0 && (
                        <div className="whitespace-nowrap text-xs font-normal text-base-content/60">
                          {t.historyPage.returnedAmount.replace('{amount}', formatCents(returned, lang, currency))}
                        </div>
                      )}
                    </td>
                    <td>
                      {sale.is_cancelled ? (
                        <Badge code="cancelled">{t.status.cancelled}</Badge>
                      ) : (
                        <Badge code={fullyReturned(sale) ? 'returned' : sale.status}>
                          {fullyReturned(sale) ? t.returns.fullyReturned : t.status[sale.status]}
                        </Badge>
                      )}
                    </td>
                    <td>
                      <Badge code={saleKind(sale)}>{kindLabel(sale)}</Badge>
                    </td>
                    <td className="text-xs">{cashierOf(sale)}</td>
                    <td>
                      <div className="flex flex-nowrap justify-end gap-1 whitespace-nowrap">
                        <button type="button" className="btn btn-sm" onClick={() => setSelectedSale(sale)}>
                          {t.common.view}
                        </button>
                        <button type="button" className="btn btn-primary btn-sm" onClick={() => openReceipt(sale)}>
                          {t.receipt.title}
                        </button>
                        {cancelButton(sale, 'btn-ghost btn-sm text-error')}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </TableBox>
      </Async>}
      {dateParams && !loading && !error && nextOffset !== null && (
        <div className="flex justify-center">
          <Button className="btn-outline btn-sm" loading={loadingMore} onClick={() => void loadMore()}>
            {t.common.loadMore}
          </Button>
        </div>
      )}

      {selectedSale && (
        <Modal
          title={
            <>
              <span>
                {t.historyPage.detailsTitle} <bdi dir="ltr">#{selectedSale.order_number}</bdi>
              </span>
              <Badge code={selectedSale.is_cancelled ? 'cancelled' : saleKind(selectedSale)} className="">
                {selectedSale.is_cancelled ? t.status.cancelled : fullyReturned(selectedSale) ? t.returns.fullyReturned : kindLabel(selectedSale)}
              </Badge>
            </>
          }
          onClose={() => setSelectedSale(null)}
          className="max-w-xl"
          actions={
            <>
              {canAdjust(selectedSale) && (
                <div className="me-auto flex flex-wrap gap-2">
                  <Button className="btn-sm" disabled={adjustmentPending(selectedSale)} onClick={() => startAdjustment(selectedSale, false)}>
                    {t.returns.action}
                  </Button>
                  {cancelButton(selectedSale, 'btn-error btn-outline btn-sm')}
                </div>
              )}
              <button type="button" className="btn btn-sm" onClick={() => setSelectedSale(null)}>
                {t.common.close}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => {
                  openReceipt(selectedSale);
                  setSelectedSale(null);
                }}
              >
                {t.receipt.title}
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
            <bdi dir="ltr">{formatDateTime(selectedSale.occurred_at, settings.timeZone)}</bdi> · {t.historyPage.cashier}: {cashierOf(selectedSale)}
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
                  {selectedSale.returns.length > 0 && <th>{t.returns.remaining}</th>}
                  <th className="text-end">{t.tables.total}</th>
                </tr>
              </thead>
              <tbody>
                {remainingItems(selectedSale).map((item) => (
                  <tr key={`${item.variant ?? item.product}-${item.id}`}>
                    <td className="font-medium">{variantLabel(item.product_name, item.variant_name)}</td>
                    <td className="whitespace-nowrap tabular-nums">{money(item.unit_price)}</td>
                    <td>{item.quantity}</td>
                    {selectedSale.returns.length > 0 && <td>{item.available}</td>}
                    <td className="whitespace-nowrap text-end font-semibold tabular-nums">{money(item.line_total)}</td>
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
            <SalePaidRows sale={selectedSale} />
            {wireToCents(selectedSale.remaining) > 0 && (
              <Row label={t.tables.remaining} className="text-warning">
                {money(selectedSale.remaining)}
              </Row>
            )}
          </div>
          {selectedSale.returns.map((entry) => (
            <div key={entry.id} className="card card-sm mt-3 bg-base-200">
              <div className="card-body gap-2 text-sm">
                <Row label={entry.is_cancel ? t.status.cancelled : t.returns.title}>
                  <bdi dir="ltr">{formatDateTime(entry.occurred_at, settings.timeZone)}</bdi>
                </Row>
                <Row label={t.returns.reason}><bdi>{entry.reason}</bdi></Row>
                {entry.lines.map((line) => {
                  const item = selectedSale.items.find(item => item.id === line.item_id);
                  return item && <Row key={line.item_id} label={variantLabel(item.product_name, item.variant_name)}>
                    {line.quantity} × {money(item.unit_price)}
                  </Row>;
                })}
                <Row label={t.returns.value}>{money(entry.total)}</Row>
                <Button className="btn-xs self-start" onClick={() => setReceipt({
                  orderNumber: selectedSale.order_number,
                  input: { kind: 'return_receipt', id: entry.id },
                })}>{t.returns.receipt}</Button>
              </div>
            </div>
          ))}
          {(selectedSale.notes ?? '').trim() && (
            <div className="card card-sm mt-3 bg-base-200">
              <div className="card-body text-xs whitespace-pre-wrap">{(selectedSale.notes ?? '').trim()}</div>
            </div>
          )}
        </Modal>
      )}

      {adjustment && (
        <SaleReturnDialog sale={adjustment.sale} cancel={adjustment.cancel} busy={saving}
          error={adjustmentError} onClose={() => setAdjustment(null)}
          onSubmit={(fields, lines) => void submitAdjustment(fields, lines)} />
      )}

      {receipt && (
        <Modal
          title={
            <span>
              {receipt.input.kind === 'return_receipt' ? t.returns.receipt : t.receipt.title} <bdi dir="ltr">#{receipt.orderNumber}</bdi>
            </span>
          }
          onClose={() => setReceipt(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" onClick={() => setReceipt(null)}>
                {t.common.close}
              </button>
              <Button className="btn-primary btn-sm" loading={printing.isPrinting(receipt.input)} onClick={() => void printing.print(receipt.input)}>
                {t.historyPage.reprintReceipt}
              </Button>
            </>
          }
        >
          <div className="mt-3 flex flex-col gap-3">
            {printing.failure?.input.id === receipt.input.id && printing.failure?.input.kind === receipt.input.kind && printWarning}
            <DocumentPreview input={receipt.input} />
          </div>
        </Modal>
      )}
    </div>
  );
}
