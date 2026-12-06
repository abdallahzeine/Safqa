import { useCallback, useMemo, useState } from 'react';
import { api, apiErrorCode, errorMessage, variantLabel, type Sale } from '../api/client';
import type { CommandInput, DocumentRequest } from '../api/contracts';
import { useAuth } from '../auth/AuthContext';
import { Banner } from '../components/Banner';
import { DocumentPreview } from '../components/DocView';
import { PeriodFilter } from '../components/PeriodFilter';
import PrintWarning from '../components/PrintWarning';
import { useBanner } from '../components/useBanner';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Badge, Button, Field, Modal, PageHeader, Panel, Row, Stat, Stats, TableBox } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { cancelConsequence, type CancelConsequence } from '../utils/cancelConsequence';
import { formatDateTime, localOffsetMinutes } from '../utils/dates';
import { formatAmount, formatCents, formatMoney } from '../utils/format';
import { formatWire, sumCents, wireToCents } from '../utils/money';
import { DEFAULT_PERIOD, periodParams } from '../utils/period';
import { saleKind } from '../utils/saleKind';

type SaleParams = CommandInput<'sales_list'>;
type SaleFilter = 'all' | 'cash' | 'card' | 'later' | 'part' | 'cancelled';

// Unicode isolates (FSI, PDI): keep a name in its own direction inside a sentence of the other language.
const NAME_START = String.fromCharCode(0x2068);
const NAME_END = String.fromCharCode(0x2069);

// What each choice of the one filter means to Rust's own filters. Only "Cancelled" shows cancelled sales.
const FILTER_PARAMS: Record<Exclude<SaleFilter, 'all'>, Pick<SaleParams, 'status' | 'method' | 'is_cancelled'>> = {
  cash: { status: 'paid', method: 'cash', is_cancelled: false },
  card: { status: 'paid', method: 'card', is_cancelled: false },
  later: { status: 'debt', is_cancelled: false },
  part: { status: 'partial', is_cancelled: false },
  cancelled: { is_cancelled: true },
};

export default function HistoryPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, lang, currency } = useLanguage();
  const offsetMinutes = localOffsetMinutes();
  const { isAdmin } = useAuth();
  const { showError, showWarning, clearError } = useBanner();
  const emptyMessage = useEmptyText();
  const printing = useDocumentPrint();
  const money = (v: string) => formatMoney(v, lang, currency);
  const kindLabel = (sale: Sale) => t.historyPage.kind[saleKind(sale)];

  const [period, setPeriod] = useState(DEFAULT_PERIOD);
  const [saleFilter, setSaleFilter] = useState<SaleFilter>('all');
  const [searchQuery, setSearchQuery] = useState('');
  const debouncedSearch = useDebounced(searchQuery.trim());

  const [selectedSale, setSelectedSale] = useState<Sale | null>(null);
  const [receipt, setReceipt] = useState<{ orderNumber: number; input: DocumentRequest } | null>(null);

  function openReceipt(sale: Sale) {
    setReceipt({
      orderNumber: sale.order_number,
      input: { kind: 'receipt', id: sale.id, utc_offset_minutes: offsetMinutes },
    });
  }

  const printWarning = <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />;
  // The sale to cancel, and the customer whose debt it holds (the sale reply has no customer name).
  const [cancelTarget, setCancelTarget] = useState<{ sale: Sale; customer: string | null } | null>(null);
  const [lookingUp, setLookingUp] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  // Why Rust refused the cancel, said inside the question (a banner on the page would sit behind the dialog).
  const [cancelError, setCancelError] = useState<string | null>(null);

  const dateParams = useMemo(() => periodParams(period), [period]);
  // "Today" is where the page starts, not something the person chose. Anything "Clear filters" would undo counts as a filter.
  const filterOn = debouncedSearch !== '' || saleFilter !== 'all' || period.preset !== DEFAULT_PERIOD.preset;
  const fetchSales = useCallback(() => {
    if (dateParams === null) return Promise.resolve([]);
    const params: SaleParams = { ...dateParams, ...(saleFilter === 'all' ? {} : FILTER_PARAMS[saleFilter]) };
    if (debouncedSearch) params.search = debouncedSearch;
    return api.allSales(params);
  }, [dateParams, saleFilter, debouncedSearch]);
  const { data: sales, loading, error, reload } = useLoad<Sale[]>(fetchSales, []);

  const activeSales = useMemo(() => sales.filter((s) => !s.is_cancelled), [sales]);
  const totalRevenue = useMemo(() => sumCents(activeSales.map((s) => wireToCents(s.total))), [activeSales]);

  const cashierOf = (sale: Sale) => sale.created_by_username || (sale.created_by != null ? `#${sale.created_by}` : '—');

  function clearFilters() {
    setPeriod(DEFAULT_PERIOD);
    setSaleFilter('all');
    setSearchQuery('');
  }

  // Cancelling clears the debt of this sale, so find whose debt it is before asking.
  async function startCancel(sale: Sale) {
    clearError();
    setCancelError(null);
    if (wireToCents(sale.remaining) === 0) {
      setCancelTarget({ sale, customer: null });
      return;
    }
    setLookingUp(true);
    try {
      const openDebts = await api.allDebts({ status: 'open' });
      const debt = openDebts.find((d) => d.sale === sale.id);
      setCancelTarget({ sale, customer: debt?.customer_name ?? null });
    } catch (err) {
      // The details dialog (if the cancel button was in it) closes, so the banner on the page is seen.
      setSelectedSale(null);
      showError(errorMessage(err, t));
    } finally {
      setLookingUp(false);
    }
  }

  const amountText = (cents: number) => formatAmount(formatWire(cents), lang);

  // The sentences of the cancel prompt. A name is isolated so an Arabic or English name reads in order.
  function cancelLines(c: CancelConsequence): string[] {
    const lines: string[] = [];
    const refunds: [number, string][] = [
      [c.drawerCents, t.historyPage.cancelGiveBackCash],
      [c.cashCents, t.historyPage.cancelGiveBackCashOutside],
      [c.cardCents, t.historyPage.cancelGiveBackCard],
      [c.otherCents, t.historyPage.cancelGiveBack],
    ];
    for (const [cents, template] of refunds) {
      if (cents > 0) lines.push(template.replace('{amount}', () => amountText(cents)));
    }
    if (c.clearsDebtOf !== null) {
      const name = c.clearsDebtOf;
      lines.push(
        t.historyPage.cancelClearsDebt
          .replace('{name}', () => `${NAME_START}${name}${NAME_END}`)
          .replace('{amount}', () => amountText(c.debtCents)),
      );
    }
    return lines;
  }

  async function handleConfirmCancel() {
    if (!cancelTarget || cancelTarget.sale.is_cancelled) return;
    setCancelling(true);
    setCancelError(null);
    try {
      const { sale, duplicate } = await api.cancelSale(cancelTarget.sale.id);
      if (duplicate) {
        // Someone cancelled it already. The details dialog closes so the warning on the page is seen.
        setSelectedSale(null);
        showWarning(t.historyPage.alreadyCancelled);
      } else {
        // The sale showing as cancelled is the confirmation.
        setSelectedSale((s) => (s?.id === sale.id ? sale : s));
      }
      setCancelTarget(null);
      await reload();
    } catch (err) {
      // A cash refund comes out of the open drawer, so Rust asks for one first.
      setCancelError(apiErrorCode(err) === 'register_required' ? t.historyPage.cancelNeedsDrawer : errorMessage(err, t));
    } finally {
      setCancelling(false);
    }
  }

  const cancelButton = (sale: Sale, size: string) =>
    !sale.is_cancelled &&
    isAdmin && (
      <button type="button" className={`btn btn-error btn-outline ${size}`} disabled={lookingUp} onClick={() => void startCancel(sale)}>
        {t.actions.cancelSale}
      </button>
    );

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t.historyPage.title} desc={t.pageDescription.history} />
      {!receipt && printWarning}

      <Panel>
        <PeriodFilter value={period} onChange={setPeriod} />
        <div className="grid grid-cols-1 items-end gap-4 border-t border-base-300 pt-2 sm:grid-cols-2 md:grid-cols-3">
          <Field label={t.forms.method}>
            <select className="select select-sm w-full" value={saleFilter} onChange={(e) => setSaleFilter(e.target.value as SaleFilter)}>
              <option value="all">{t.historyPage.allKinds}</option>
              <option value="cash">{t.historyPage.kind.cash}</option>
              <option value="card">{t.historyPage.kind.card}</option>
              <option value="later">{t.historyPage.kind.later}</option>
              <option value="part">{t.historyPage.kind.part}</option>
              <option value="cancelled">{t.status.cancelled}</option>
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

      {dateParams && (
        <Stats>
          <Stat title={t.dashboard.totalOrders} value={activeSales.length} />
          <Stat title={t.dashboard.totalRevenue} value={formatCents(totalRevenue, lang, currency)} tone="text-primary" />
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
              {sales.map((sale) => (
                <tr key={sale.id} className={sale.is_cancelled ? 'opacity-60' : ''}>
                  <td className="font-mono font-bold">
                    <span className={sale.is_cancelled ? 'text-error line-through' : ''}>#{sale.order_number}</span>
                  </td>
                  <td className="text-xs"><bdi dir="ltr">{formatDateTime(sale.occurred_at, offsetMinutes)}</bdi></td>
                  <td>{sale.items.length}</td>
                  <td className="font-bold">{money(sale.total)}</td>
                  <td>
                    {sale.is_cancelled ? (
                      <Badge code="cancelled">{t.status.cancelled}</Badge>
                    ) : (
                      <Badge code={sale.status}>{t.status[sale.status]}</Badge>
                    )}
                  </td>
                  <td>
                    <Badge code={saleKind(sale)}>{kindLabel(sale)}</Badge>
                  </td>
                  <td className="text-xs">{cashierOf(sale)}</td>
                  <td>
                    <div className="flex justify-end gap-2">
                      <button type="button" className="btn btn-xs" onClick={() => setSelectedSale(sale)}>
                        {t.common.view}
                      </button>
                      <button type="button" className="btn btn-primary btn-xs" onClick={() => openReceipt(sale)}>
                        {t.receipt.title}
                      </button>
                      {cancelButton(sale, 'btn-xs')}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableBox>
      </Async>}

      {selectedSale && (
        <Modal
          title={
            <>
              <span>
                {t.historyPage.detailsTitle} #{selectedSale.order_number}
              </span>
              <Badge code={selectedSale.is_cancelled ? 'cancelled' : saleKind(selectedSale)} className="">
                {selectedSale.is_cancelled ? t.status.cancelled : kindLabel(selectedSale)}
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
                  openReceipt(selectedSale);
                  setSelectedSale(null);
                }}
              >
                {t.receipt.title}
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
            <bdi dir="ltr">{formatDateTime(selectedSale.occurred_at, offsetMinutes)}</bdi> · {t.historyPage.cashier}: {cashierOf(selectedSale)}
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
            <Row label={wireToCents(selectedSale.amount_paid) > 0 ? `${t.tables.paid} (${t.status[selectedSale.method]})` : t.tables.paid}>
              {money(selectedSale.amount_paid)}
            </Row>
            {wireToCents(selectedSale.remaining) > 0 && (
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
          title={t.actions.cancelSale}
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
          <div className="flex flex-col gap-2 py-3 text-sm">
            <p className="font-semibold">{t.historyPage.cancelAsk.replace('{order}', String(cancelTarget.sale.order_number))}</p>
            {cancelLines(cancelConsequence({ ...cancelTarget.sale, customer_name: cancelTarget.customer })).map((line) => (
              <p key={line}>{line}</p>
            ))}
            <p className="text-xs opacity-70">{t.historyPage.cancelStays}</p>
            {cancelError !== null && (
              <Banner kind="error" onClose={() => setCancelError(null)}>
                {cancelError}
              </Banner>
            )}
          </div>
        </Modal>
      )}

      {receipt && (
        <Modal
          title={`${t.receipt.title} #${receipt.orderNumber}`}
          onClose={() => setReceipt(null)}
          className="max-w-sm"
          actions={
            <>
              <Button className="btn-primary btn-sm" loading={printing.isPrinting(receipt.input)} onClick={() => void printing.print(receipt.input)}>
                {t.historyPage.reprintReceipt}
              </Button>
              <button type="button" className="btn btn-sm" onClick={() => setReceipt(null)}>
                {t.common.close}
              </button>
            </>
          }
        >
          <div className="mt-3 flex flex-col gap-3">
            {printing.failure?.input.id === receipt.input.id && printWarning}
            <DocumentPreview input={receipt.input} />
          </div>
        </Modal>
      )}
    </div>
  );
}
