import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { FormEvent, KeyboardEvent as ReactKeyboardEvent } from 'react';
import { ChevronUp, Search, X } from 'lucide-react';
import { api, activeVariants, apiErrorCode, variantLabel, type Product, type ProductVariant } from '../api/client';
import type { DocumentRequest } from '../api/contracts';
import type { ResolvedOperation } from '../api/recorded';
import { useAuth } from '../auth/AuthContext';
import { useCart } from '../cart/CartProvider';
import { DocumentPreview } from '../components/DocView';
import OpenDrawerForm from '../components/OpenDrawerForm';
import { usePending } from '../components/PendingBanner';
import PrintWarning from '../components/PrintWarning';
import { useBanner } from '../components/useBanner';
import { useDocumentPrint } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Button, Choice, EmptyBox, Field, KeyHint, Modal, Panel, QtyStepper, Row } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { categoryChips, type CategoryChip } from '../utils/categoryChips';
import {
  changeDue,
  checkoutResult,
  checkoutView,
  choiceDraftPatch,
  choiceFromDraft,
  payKeyAction,
  refusalEffect,
  saleInput,
  type CartLine,
  type CheckoutInput,
  type CheckoutMessage,
  type CheckoutResult,
  type PayChoice,
} from '../utils/checkout';
import CustomerPicker from '../components/CustomerPicker';
import type { CustomerAccount } from '../utils/customerNames';
import { parseWholeNumber } from '../utils/digits';
import { priceRange } from '../utils/format';
import { itemsCount } from '../utils/itemsCount';
import { lineTotal } from '../utils/money';
import type { PageLinks } from '../utils/pageLinks';

const GRID_LIMIT = 8;
const UNDO_CLEAR_MS = 5_000;

const NON_TEXT_INPUTS = new Set(['button', 'checkbox', 'color', 'file', 'image', 'radio', 'range', 'reset', 'submit']);

/** True when typing here should type characters (so a "1" must stay a "1"). */
function isTextField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  return target instanceof HTMLInputElement && !NON_TEXT_INPUTS.has(target.type);
}

/** The sale with this reference, if `resolve()` found it saved. */
function savedSale(found: ResolvedOperation[], reference: string) {
  for (const item of found) {
    if (item.state === 'committed' && item.command === 'sale_create' && item.result.sale.client_reference === reference) {
      return item.result;
    }
  }
  return null;
}

// sale-03: direct quantity entry for cart lines. +/- kept, input commits live
// so line amount + cart total (both derived from cart) stay in sync.
function QtyInput({ value, onQtyChange, ariaLabel }: { value: number; onQtyChange: (qty: number) => void; ariaLabel: string }) {
  const [text, setText] = useState(String(value));
  const [focused, setFocused] = useState(false);

  // While typing only positive values apply; 0 (remove line) is committed on blur.
  function commit(raw: string, allowZero = false): boolean {
    const n = parseWholeNumber(raw);
    if (n === null) return false;
    if (n <= 0 && !allowZero) return true;
    onQtyChange(n);
    return true;
  }

  return (
    <input
      type="text"
      inputMode="numeric"
      aria-label={ariaLabel}
      value={focused ? text : String(value)}
      onFocus={() => {
        setText(String(value));
        setFocused(true);
      }}
      onChange={(e) => {
        setText(e.target.value);
        if (e.target.value !== '') commit(e.target.value);
      }}
      onBlur={(e) => {
        setFocused(false);
        if (!commit(e.target.value, true)) setText(String(value));
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
      }}
      className="input input-lg w-14 px-1 text-center font-bold"
    />
  );
}

export default function SalesPage({ openPrinterSettings, openProducts }: PageLinks) {
  const { t, lang, currency } = useLanguage();
  const { showWarning, clearError } = useBanner();
  const printing = useDocumentPrint();
  const emptyMessage = useEmptyText();
  const { settings, loaded, failed, reload } = useShopSettings();
  const { recorder, isAdmin } = useAuth();
  const { lines, draft, add, setQty, setLines, setDraft, clear, persistWarning, tooLarge, dismissTooLarge } = useCart();
  const { ready: pendingReady, waiting, check } = usePending();
  const { money, moneyCents, formatError } = useFormat();

  const [query, setQuery] = useState('');
  const debouncedQuery = useDebounced(query.trim(), 250);
  const [visibleCount, setVisibleCount] = useState(GRID_LIMIT);
  const [activeCat, setActiveCat] = useState<CategoryChip['key']>('all');
  const [variantPicker, setVariantPicker] = useState<Product | null>(null);
  const [cartOpen, setCartOpen] = useState(false);
  const [clearedLines, setClearedLines] = useState<CartLine[] | null>(null);
  // A payment is on its way to Rust (or being looked up after a lost reply).
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const inFlight = useRef(false);
  const [lastSale, setLastSale] = useState<{ orderNumber: number; receipt: DocumentRequest; change: string | null | undefined } | null>(null);
  // Starts where the saved draft was left, so a reopened window shows the same choice.
  const [payChoice, setPayChoice] = useState<PayChoice | null>(() => choiceFromDraft(draft));
  // The cash typed lives in the saved draft, so it also survives closing the window.
  const received = draft.received;
  const payFormId = useId();
  const receivedRef = useRef<HTMLInputElement>(null);
  const amountRef = useRef<HTMLInputElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const saveRef = useRef<HTMLButtonElement>(null);
  // Bumped when a choice is picked, so focus moves to its first field even when the choice is the same one.
  const [focusTick, setFocusTick] = useState(0);
  const [serverShortCents, setServerShortCents] = useState<number | null>(null);
  // Any other refusal from Rust, said in the Pay panel's message line (the panel is a dialog, so a page banner would sit behind it).
  const [serverError, setServerError] = useState<string | null>(null);
  const [customers, setCustomers] = useState<CustomerAccount[]>([]);
  const showCustomer = payChoice === 'later' || payChoice === 'part';
  const paymentMessageId = useId();
  // Is a drawer open? `null` until Rust has answered (or if it could not): then no notice shows.
  const [drawerOpen, setDrawerOpen] = useState<boolean | null>(null);
  const [lastCounted, setLastCounted] = useState<string | null>(null);
  const [openDrawerDialog, setOpenDrawerDialog] = useState(false);
  // Bumped to read the drawer again.
  const [drawerReadTick, setDrawerReadTick] = useState(0);

  useEffect(() => {
    const wide = window.matchMedia('(min-width: 1100px)');
    const closeCartOnWide = () => {
      if (wide.matches) setCartOpen(false);
    };
    wide.addEventListener('change', closeCartOnWide);
    return () => wide.removeEventListener('change', closeCartOnWide);
  }, []);

  // Collapse the grid back to 8 on every new search.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setVisibleCount(GRID_LIMIT);
  }, [debouncedQuery]);

  // Prices in the cart stay as the customer saw them. Rust tells us at Pay time if one changed.
  const fetchPicker = useCallback(
    () => api.allProducts({ ordering: 'name', is_active: true, ...(debouncedQuery ? { search: debouncedQuery } : {}) }),
    [debouncedQuery],
  );
  const { data: products, loading: pickerLoading, error: pickerError, reload: reloadPicker } = useLoad<Product[]>(fetchPicker, []);

  useEffect(() => {
    if (clearedLines === null) return;
    const timer = window.setTimeout(() => setClearedLines(null), UNDO_CLEAR_MS);
    return () => window.clearTimeout(timer);
  }, [clearedLines]);

  // Rust says which drawer is open. A sale never opens or closes one, so this runs on load, after
  // the Open drawer dialog, and when a stored request settles (a lost "open drawer" retried from the banner).
  const waitingCount = waiting.length;
  useEffect(() => {
    let live = true;
    api
      .getCurrentRegister({ blind: true })
      .then((current) => {
        if (!live) return;
        setDrawerOpen(current.session?.status === 'open');
        setLastCounted(current.last_counted_total);
      })
      .catch(() => {
        // Checkout still validates the drawer before accepting cash.
      });
    return () => {
      live = false;
    };
  }, [drawerReadTick, waitingCount]);

  useEffect(() => {
    if (!draft.checkoutOpen || !showCustomer) return;
    let live = true;
    api.customers().then((outstanding) => {
      if (live) setCustomers(outstanding);
    }).catch(() => {});
    return () => { live = false; };
  }, [draft.checkoutOpen, showCustomer]);

  // A product with no active size cannot be sold, so it is never a card (older data can still hold one).
  // Everything below (category chips, counts, search results, the grid) starts from this list.
  const sellable = useMemo(() => products.filter((product) => activeVariants(product).length > 0), [products]);
  const chips = useMemo(() => categoryChips(sellable), [sellable]);
  const filteredProducts = useMemo(() => {
    // A search already narrows the list on the server: never hide matches by category.
    if (debouncedQuery) return sellable;
    const selected = chips.find(({ key }) => key === activeCat);
    if (!selected || selected.key === 'all') return sellable;
    return sellable.filter((product) => product.category.trim() === selected.name);
  }, [activeCat, chips, debouncedQuery, sellable]);
  const visibleProducts = filteredProducts.slice(0, visibleCount);
  const hasMore = filteredProducts.length > visibleCount;

  const countText = (n: number) => itemsCount(n, lang, t.historyPage.itemsCount);
  const lastChange = changeDue(lastSale?.change);

  const salePending = waiting.some((item) => item.operation.command === 'sale_create');
  // Every checkout rule reads these values: what the Pay button, the Pay panel and the Save button show and allow.
  const checkoutInput: CheckoutInput = {
    lines,
    draft,
    choice: payChoice,
    drawerOpen,
    idle: loaded && pendingReady && !busy && !salePending,
    refusal: { shortCents: serverShortCents, error: serverError },
  };
  const checkout = checkoutView(checkoutInput);
  // The cart, in cents. This is a preview: Rust's reply is the truth.
  const { totalCents } = checkout;
  const cartCount = lines.reduce((sum, line) => sum + line.quantity, 0);
  const qtyByVariant = new Map<number, number>(lines.map((line) => [line.variant, line.quantity]));
  const qtyByProduct = new Map<number, number>();
  for (const line of lines) qtyByProduct.set(line.product, (qtyByProduct.get(line.product) ?? 0) + line.quantity);

  function messageText(message: CheckoutMessage | null): string {
    if (message === null) return '';
    switch (message.kind) {
      case 'server_error':
        return message.text;
      case 'short':
        return t.checkout.short.replace('{amount}', moneyCents(message.cents));
      case 'change':
        return `${t.sales.change} ${moneyCents(message.cents)}`;
      case 'pick_customer':
        return t.accounts.pick;
      case 'part_not_less':
        return t.checkout.partNotLess;
      case 'bad_amount':
        return message.part ? t.debts.invalidAmount : t.sales.invalidPaid;
      case 'card_hint':
        return t.checkout.cardHint;
    }
  }
  const paymentMessage = messageText(checkout.message);

  const drawerAlert = (
    <div role="status" className="alert alert-warning alert-soft py-2 text-sm">
      <div className="flex flex-col">
        <span className="font-bold">{t.sales.drawerClosed}</span>
        <span>{t.sales.drawerClosedHint}</span>
      </div>
      <button type="button" className="btn btn-lg" onClick={() => setOpenDrawerDialog(true)}>
        {t.sales.openDrawer}
      </button>
    </div>
  );

  const choices: { id: PayChoice; label: string }[] = [
    { id: 'cash', label: t.status.cash },
    { id: 'card', label: t.status.card },
    { id: 'later', label: t.checkout.payLater },
    { id: 'part', label: t.checkout.partNow },
  ];

  const checkingSale = checking || (!pendingReady && draft.clientReference !== '');
  const saleOutstanding = busy || checkingSale || salePending;
  const showUndo = clearedLines !== null && lines.length === 0;

  // The cashier changed something: what Rust said about the last try no longer applies.
  function forgetRefusal() {
    setServerShortCents(null);
    setServerError(null);
  }

  function clearCart() {
    if (saleOutstanding || inFlight.current || lines.length === 0) return;
    setClearedLines([...lines]);
    clear();
  }

  function undoClear() {
    if (saleOutstanding || inFlight.current || clearedLines === null) return;
    setLines((current) => current.length === 0 ? clearedLines : current);
    setClearedLines(null);
  }

  function addToCart(product: Product, variant: ProductVariant) {
    add(product, variant);
    setClearedLines(null);
  }

  function step(product: Product, variant: ProductVariant, delta: 1 | -1) {
    if (delta > 0) addToCart(product, variant);
    else setQty(variant.id, (qtyByVariant.get(variant.id) ?? 0) - 1);
  }

  function handleProductClick(product: Product) {
    // Only products with at least one active size are shown as cards, so there is always one to sell.
    const actives = activeVariants(product);
    if (actives.length === 1) addToCart(product, actives[0]);
    else setVariantPicker(product);
  }

  function openPay() {
    if (!checkout.canOpen || inFlight.current) return;
    setCartOpen(false);
    // The panel opens as it was left: closed with Esc, or the window closed, keeps the choice and the typed values.
    // A sale being saved or cancelled empties the draft, so the next customer starts clean.
    setPayChoice(choiceFromDraft(draft));
    forgetRefusal();
    setCustomers([]);
    setDraft({ checkoutOpen: true, note: '' });
  }

  function choosePayment(choice: PayChoice) {
    if (!checkout.canOpen || inFlight.current) return;
    setPayChoice(choice);
    setFocusTick((n) => n + 1);
    forgetRefusal();
    setDraft(choiceDraftPatch(choice, draft));
  }

  function setCustomerName(customerName: string) {
    forgetRefusal();
    setDraft({ customerName, customerId: undefined });
  }

  // The sale is saved (or was found saved): show it, empty the cart, print if the shop wants that.
  function finishSale(result: CheckoutResult) {
    const receipt: DocumentRequest = { kind: 'receipt', id: result.sale.id };
    setLastSale({ orderNumber: result.sale.order_number, receipt, change: result.sale.change });
    clear();
    if (result.note === 'outside_shift') showWarning(t.sales.outsideShift);
    if (result.shouldPrint) void printing.print(receipt);
  }

  async function handleFailure(err: unknown, reference: string) {
    const effect = refusalEffect(err);
    if (effect?.kind === 'price_changed') {
      // Keep the cart with the new prices. The next Pay press is a new request with a new reference.
      setLines(effect.update);
      setDraft({ checkoutOpen: false, clientReference: '' });
      showWarning(t.sales.pricesChanged);
      return;
    }

    if (effect?.kind === 'not_sellable') {
      setLines(effect.update);
      setDraft({ checkoutOpen: false, clientReference: '' });
      showWarning(t.sales.notSellable);
      return;
    }

    const code = apiErrorCode(err);
    if (code === 'register_required') {
      setDrawerOpen(false);
      setDrawerReadTick((tick) => tick + 1);
    }
    if (code === 'outcome_unknown' || code === 'invalid_response') {
      // No answer, so we do not know. Ask Rust before anything else; never pay again under a new reference.
      setDraft({ checkoutOpen: false });
      setChecking(true);
      try {
        const found = await check();
        const saved = savedSale(found, reference);
        // Not found: the pending banner now shows it, with Retry and Discard.
        if (saved !== null) finishSale(checkoutResult(saved, settings, true));
      } finally {
        setChecking(false);
      }
      return;
    }

    // Rust said no and nothing was saved.
    setDraft({ clientReference: '' });
    if (effect?.kind === 'cash_short') {
      setServerShortCents(effect.shortCents);
      return;
    }
    // The Pay panel is still open, so the refusal is said there.
    setServerError(formatError(err));
  }

  async function savePayment() {
    if (inFlight.current || recorder === null) return;
    // A new request: a new reference. The draft keeps it, so after a restart the app knows which sale was being paid.
    const reference = crypto.randomUUID();
    const sale = saleInput(checkoutInput, reference);
    if (sale === null) return;
    inFlight.current = true;
    setBusy(true);
    clearError();
    setServerError(null);
    setDraft({ clientReference: reference });
    try {
      finishSale(checkoutResult(await recorder.run('sale_create', sale), settings, false));
    } catch (err) {
      await handleFailure(err, reference);
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  // Focus goes to the first field of the choice, or Save for card so Enter confirms it.
  // The panel's own effect has opened the dialog by then (child effects run first).
  useEffect(() => {
    if (!draft.checkoutOpen) return;
    const field =
      payChoice === 'cash' ? receivedRef
        : payChoice === 'part' ? amountRef
          : payChoice === 'later' ? nameRef
            : payChoice === 'card' ? saveRef
              : null;
    field?.current?.focus();
  }, [draft.checkoutOpen, payChoice, focusTick]);

  // F2 opens the Pay panel; 1–4 pick Cash / Card / Pay later / Part now while it is open.
  // Esc and Enter are the panel's own: Esc closes the dialog, Enter submits its form.
  // Keys do nothing while a sale is being sent or under another dialog. The last receipt does not stop them.
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      // Decided once: preventDefault marks the event as handled, so asking again would give nothing.
      const action = payKeyAction(e, {
        blocked: busy || checking || inFlight.current || openDrawerDialog || variantPicker !== null,
        payOpen: draft.checkoutOpen,
        inTextField: isTextField(e.target),
      });
      if (action === null) return;
      e.preventDefault();
      if (action === 'open_pay') openPay();
      else if (action !== 'ignore') choosePayment(action);
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  });

  // Save button or Enter in the panel. Only a payment that is complete is saved.
  function handlePaySubmit(e: FormEvent) {
    e.preventDefault();
    void savePayment();
  }

  // Choosing a customer moves focus to the next field, where a still-held Enter must not save the sale.
  function ignoreHeldEnter(e: ReactKeyboardEvent) {
    if (e.key === 'Enter' && e.repeat) e.preventDefault();
  }

  function handleNewSale() {
    // Keep the cart: the next customer's items may already be in it.
    setLastSale(null);
  }

  const isChangeMessage = checkout.message?.kind === 'change';

  const payButton = (className = '') => (
    <Button className={`btn-primary btn-lg shrink-0 ${className}`} loading={busy} disabled={!checkout.canOpen} aria-keyshortcuts="F2" onClick={openPay}>
      {t.checkout.title}
      <KeyHint keys="F2" />
    </Button>
  );
  const cartContents = (
    <>
      <div className="min-h-0 flex-1 space-y-2 overflow-y-auto">
        {persistWarning && (
          <div role="status" className="alert alert-warning alert-soft py-2 text-sm">
            <span>{t.cart.persistWarning}</span>
          </div>
        )}
        {tooLarge && (
          <div role="alert" className="alert alert-warning alert-soft py-2 text-sm">
            <span>{t.cart.tooLarge}</span>
            <button
              type="button"
              className="btn btn-ghost btn-square btn-sm"
              aria-label={t.common.close}
              onClick={dismissTooLarge}
            >
              <X aria-hidden="true" className="size-4" />
            </button>
          </div>
        )}
        {!loaded && failed && (
          <div role="alert" className="alert alert-warning alert-soft py-2 text-sm">
            <span>{t.sales.settingsFailed}</span>
            <button type="button" className="btn btn-lg" onClick={() => void reload()}>
              {t.common.retry}
            </button>
          </div>
        )}
        {checkingSale && (
          <div role="status" className="alert alert-info alert-soft py-2 text-sm">
            <span className="loading loading-spinner loading-xs" />
            <span>{t.sales.checking}</span>
          </div>
        )}
        {lines.length === 0 ? (
          <EmptyBox message={t.sales.emptyCart} />
        ) : (
          <ul className="list rounded-box bg-base-100">
            {lines.map((line) => {
              const label = variantLabel(line.product_name, line.variant_name);
              return (
                <li key={line.variant} className="list-row items-center gap-3 p-2 text-sm">
                  <div className="list-col-grow min-w-0 space-y-1">
                    <div className="flex items-baseline justify-between gap-2">
                      <span dir="auto" className="truncate font-medium">{label}</span>
                      <bdi className="shrink-0 font-bold">{moneyCents(lineTotal(line.expected_unit_price, line.quantity))}</bdi>
                    </div>
                    {line.unavailable && <span className="badge badge-warning badge-sm">{t.sales.unavailable}</span>}
                    <QtyStepper label={label} value={line.quantity} onStep={(d) => setQty(line.variant, line.quantity + d)}>
                      <QtyInput
                        value={line.quantity}
                        ariaLabel={`${t.forms.quantity} ${label}`}
                        onQtyChange={(next) => setQty(line.variant, next)}
                      />
                    </QtyStepper>
                  </div>
                  <button type="button" aria-label={`${t.common.delete} ${label}`} className="btn btn-square btn-ghost btn-lg" onClick={() => setQty(line.variant, 0)}>
                    <X aria-hidden="true" className="size-4" />
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
      <footer className="grid shrink-0 gap-2">
        <div className="divider my-0" />
        <Row label={t.sales.total} className="flex-wrap items-baseline text-2xl tabular-nums *:last:ms-auto">
          {moneyCents(totalCents)}
        </Row>
        {payButton()}
        {salePending && <p className="text-xs opacity-70">{t.sales.payBlockedPending}</p>}
        {(lines.length > 0 || showUndo) && (
          <div className={showUndo ? 'alert alert-info alert-soft flex justify-center gap-1 py-2 text-sm' : undefined}>
            <span role="status" className={showUndo ? undefined : 'sr-only'}>{showUndo && t.sales.cartCleared}</span>
            {showUndo && <span aria-hidden="true">·</span>}
            <button
              type="button"
              className={`btn btn-ghost btn-lg ${showUndo ? '' : 'btn-block'}`}
              disabled={saleOutstanding}
              onClick={showUndo ? undoClear : clearCart}
            >
              {showUndo ? t.sales.undoClear : t.actions.clearCart}
            </button>
          </div>
        )}
      </footer>
    </>
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4">
      {printing.failure && <div className="shrink-0"><PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} /></div>}
      {checkout.pageDrawerNotice === 'open_drawer' && <div className="shrink-0">{drawerAlert}</div>}

      <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] grid-rows-[minmax(0,1fr)] gap-6 min-[1100px]:grid-cols-[minmax(0,1fr)_360px] 2xl:grid-cols-[minmax(0,1fr)_400px]">
        <div className="flex min-h-0 min-w-0 flex-col gap-4">
          {/* Receipt disclosed only after a sale */}
          {lastSale && (
            <Panel
              title={`${t.sales.lastSale} #${lastSale.orderNumber}`}
              className="card-sm min-h-0 max-h-[min(50%,21rem)] shrink-0 [&>.card-body]:min-h-0"
            >
              {lastChange !== null && (
                <Row label={t.sales.change} className="shrink-0 flex-wrap items-baseline text-2xl font-bold tabular-nums *:last:ms-auto">
                  <bdi>{moneyCents(lastChange)}</bdi>
                </Row>
              )}
              <div className="min-h-0 overflow-auto">
                <DocumentPreview input={lastSale.receipt} />
              </div>
              <div className="card-actions grid shrink-0 grid-cols-2">
                <Button className="btn-lg" loading={printing.isPrinting(lastSale.receipt)} onClick={() => void printing.print(lastSale.receipt)}>
                  {t.common.print}
                </Button>
                <button type="button" className="btn btn-primary btn-lg" onClick={handleNewSale}>
                  {t.actions.newSale}
                </button>
              </div>
            </Panel>
          )}

          {/* Browse panel */}
          <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-4 overflow-x-hidden overflow-y-auto [&>*]:shrink-0">
            <label className="input w-full">
              <Search aria-hidden="true" className="size-4 opacity-60" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t.sales.pickerSearch}
                aria-label={t.sales.pickerSearch}
                className="grow"
              />
            </label>

            <ul className="menu menu-horizontal menu-md w-full flex-wrap gap-1 rounded-box bg-base-200">
              {chips.map((chip) => (
                <li key={chip.key} className="max-w-full">
                  <button
                    type="button"
                    aria-pressed={activeCat === chip.key}
                    onClick={() => setActiveCat(chip.key)}
                    className={activeCat === chip.key ? 'flex menu-active' : 'flex'}
                  >
                    <span className="min-w-0 wrap-anywhere">{chip.key === 'all' ? t.sales.allProducts : chip.name}</span>
                    <span className={activeCat === chip.key ? 'shrink-0 text-xs opacity-90' : 'shrink-0 text-xs opacity-60'}>{countText(chip.count)}</span>
                  </button>
                </li>
              ))}
            </ul>

            {/* Product grid with inline steppers */}
            <Async
              loading={pickerLoading}
              error={pickerError}
              onRetry={() => void reloadPicker()}
              empty={filteredProducts.length === 0}
              emptyText={emptyMessage('sales', debouncedQuery !== '')}
              emptyAction={isAdmin && debouncedQuery === '' && sellable.length === 0 && (
                <Button className="btn-primary btn-lg" onClick={openProducts}>{t.sales.goToProducts}</Button>
              )}
              rows={4}
            >
              <div className="grid grid-cols-2 gap-3 md:grid-cols-3 2xl:grid-cols-4">
                {visibleProducts.map((product) => {
                  const actives = activeVariants(product);
                  const qty = qtyByProduct.get(product.id) ?? 0;
                  const single = actives.length === 1 ? actives[0] : null;
                  const [lowPrice, highPrice] = priceRange(product, lang, currency);
                  return (
                    <div key={product.id} className="tooltip flex min-w-0" data-tip={product.name}>
                      <div
                        onClick={() => handleProductClick(product)}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          // Per-variant decrement only: multi-variant cards use the picker instead.
                          if (single) step(product, single, -1);
                        }}
                        className={`card card-sm w-full min-w-0 cursor-pointer select-none ${qty > 0 ? 'card-border border-primary' : 'bg-base-200'}`}
                      >
                        <div className="card-body">
                          <div className="flex min-h-10 flex-col gap-1.5">
                            <p className="line-clamp-2 font-medium wrap-anywhere leading-tight">{product.name}</p>
                            {actives.length > 1 && <p className="line-clamp-1 text-xs opacity-60">{actives.map((v) => v.name).join(' · ')}</p>}
                          </div>
                          {/* A card is narrow: the currency may wrap under a large price, the digits never do. */}
                          <p className="mt-auto flex grow-0 flex-wrap gap-x-1 text-sm font-bold tabular-nums sm:text-base">
                            <span>{lowPrice}</span>
                            {highPrice !== undefined && (
                              <>
                                {' – '}
                                <span>{highPrice}</span>
                              </>
                            )}
                          </p>
                          <div className="card-actions justify-end">
                            {single ? (
                              <QtyStepper
                                label={product.name}
                                value={qtyByVariant.get(single.id) ?? 0}
                                onStep={(d) => step(product, single, d)}
                              />
                            ) : (
                              <button
                                type="button"
                                className="btn btn-md btn-block min-w-0 justify-between px-3"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setVariantPicker(product);
                                }}
                              >
                                <span className="truncate">{t.sales.chooseVariant}</span>
                                <span className="badge badge-sm shrink-0">{qty}</span>
                              </button>
                            )}
                          </div>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
              {(hasMore || visibleCount > GRID_LIMIT) && (
                <div className="flex items-center justify-between gap-3">
                  <span className="text-xs opacity-60">
                    {visibleProducts.length} / {filteredProducts.length}
                  </span>
                  <button
                    type="button"
                    className="btn btn-ghost btn-lg"
                    onClick={() => setVisibleCount(hasMore ? filteredProducts.length : GRID_LIMIT)}
                  >
                    {hasMore ? t.sales.showAll : t.sales.showLess}
                  </button>
                </div>
              )}
            </Async>
          </div>
        </div>

        <aside className="hidden min-h-0 min-w-0 min-[1100px]:flex">
          {!cartOpen && (
            <Panel
              title={t.sales.cartTitle}
              actions={cartCount > 0 && <span className="badge badge-primary">{cartCount}</span>}
              className="min-h-0 min-w-0 flex-1 [&>.card-body]:min-h-0"
            >
              {cartContents}
            </Panel>
          )}
        </aside>
      </div>

      {/* The total wraps under the count, and one too long to share the line pushes Pay below it. It is never cut. */}
      <footer className="navbar shrink-0 flex-wrap gap-2 rounded-box bg-base-200 min-[1100px]:hidden">
        <button
          type="button"
          className="btn btn-ghost btn-lg h-auto min-h-(--size) min-w-min basis-0 grow-999 justify-between gap-2 py-1"
          aria-haspopup="dialog"
          aria-expanded={cartOpen}
          onClick={() => setCartOpen(true)}
        >
          <span className="flex flex-wrap items-center gap-x-2">
            <span className="sr-only">{t.sales.cartTitle}</span>
            <span>{countText(cartCount)}</span>
            <span aria-hidden="true">·</span>
            <span className="sr-only">{t.sales.total}</span>
            <bdi className="whitespace-nowrap text-lg">{moneyCents(totalCents)}</bdi>
          </span>
          <ChevronUp aria-hidden="true" className="size-4 shrink-0" />
        </button>
        {payButton('grow')}
      </footer>

      {cartOpen && (
        <Modal
          title={t.sales.cartTitle}
          className="flex max-h-[min(80dvh,36rem)] flex-col gap-2 overflow-hidden"
          onClose={() => setCartOpen(false)}
          actions={
            <form method="dialog" noValidate>
              <button type="submit" className="btn btn-lg">{t.common.close}</button>
            </form>
          }
        >
          {cartContents}
        </Modal>
      )}

      {draft.checkoutOpen && (
        <Modal
          title={t.checkout.title}
          onClose={() => setDraft({ checkoutOpen: false })}
          className="max-w-md"
          actions={
            <>
              <button type="button" className="btn btn-lg" disabled={busy} onClick={() => setDraft({ checkoutOpen: false })}>
                {t.common.cancel}
              </button>
              {payChoice !== null && (
                // The form's own submit button: Enter presses it, and a disabled one saves nothing.
                <button
                  ref={saveRef}
                  type="submit"
                  form={payFormId}
                  className="btn btn-primary btn-lg"
                  disabled={!checkout.canConfirm}
                >
                  {busy && <span className="loading loading-spinner loading-xs" />}
                  {t.common.save}
                </button>
              )}
            </>
          }
        >
          <form id={payFormId} onSubmit={handlePaySubmit} onKeyDown={ignoreHeldEnter} noValidate>
            <Row label={t.sales.total} className="my-2 flex-wrap items-baseline rounded-box bg-base-200 px-3 py-2 text-xl tabular-nums *:last:ms-auto">{moneyCents(totalCents)}</Row>
            <fieldset disabled={busy} className="fieldset gap-2 text-base">
              <div className="grid grid-cols-2 gap-2">
                {choices.map(({ id, label }, index) => (
                  <Button
                    key={id}
                    className={`btn-lg ${payChoice === id ? 'btn-primary btn-soft border-primary' : ''}`}
                    aria-pressed={payChoice === id}
                    aria-keyshortcuts={String(index + 1)}
                    onClick={() => choosePayment(id)}
                  >
                    {label}
                    <KeyHint keys={String(index + 1)} />
                  </Button>
                ))}
              </div>
              {payChoice === 'cash' && (
                <Field label={t.checkout.received}>
                  <input
                    ref={receivedRef}
                    type="text"
                    inputMode="decimal"
                    className="input input-lg w-full tabular-nums"
                    aria-label={t.checkout.received}
                    aria-describedby={paymentMessageId}
                    value={received}
                    onChange={(e) => {
                      setDraft({ received: e.target.value });
                      forgetRefusal();
                    }}
                  />
                </Field>
              )}
              {payChoice === 'part' && (
                <>
                  <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-3">
                    <Field label={t.checkout.amountPaid}>
                      <input
                        ref={amountRef}
                        type="text"
                        inputMode="decimal"
                        className="input input-lg w-full tabular-nums"
                        aria-label={t.checkout.amountPaid}
                        value={draft.payAmount}
                        onChange={(e) => {
                          setDraft({ payAmount: e.target.value });
                          forgetRefusal();
                        }}
                      />
                    </Field>
                    <Field label={t.forms.method}>
                      <Choice
                        value={checkout.partMethod}
                        itemClass="btn-lg"
                        onChange={(method) => {
                          setDraft({ method });
                          forgetRefusal();
                        }}
                        options={[
                          { id: 'cash', label: t.status.cash },
                          { id: 'card', label: t.status.card },
                        ]}
                      />
                    </Field>
                  </div>
                  {/* Optional: left blank, the sale records no cash handed over and its receipt shows no change. */}
                  {checkout.partMethod === 'cash' && (
                    <Field label={t.checkout.handedOver}>
                      <input
                        type="text"
                        inputMode="decimal"
                        className="input input-lg w-full tabular-nums"
                        aria-label={t.checkout.handedOver}
                        aria-describedby={paymentMessageId}
                        value={draft.partReceived}
                        onChange={(e) => {
                          setDraft({ partReceived: e.target.value });
                          forgetRefusal();
                        }}
                      />
                    </Field>
                  )}
                </>
              )}
              {/* Part now keeps the line while the amount is being typed, so the panel does not jump. */}
              {(payChoice === 'part' || checkout.debtCents !== null) && (
                <Row label={t.checkout.goesOnAccount} className="flex-wrap tabular-nums *:last:ms-auto">
                  <bdi className="whitespace-nowrap">{checkout.debtCents === null ? '—' : moneyCents(checkout.debtCents)}</bdi>
                </Row>
              )}
              {showCustomer && (
                <CustomerPicker accounts={customers} query={draft.customerName} selected={draft.customerId}
                  disabled={busy} inputRef={nameRef} onSearch={setCustomerName} onSelect={account => {
                    forgetRefusal();
                    setDraft({ customerName: account.name, customerId: account.id });
                    setCustomers(rows => rows.some(row => row.id === account.id) ? rows : [...rows, account]);
                    setFocusTick(n => n + 1);
                  }} />
              )}
            </fieldset>
            <p
              id={paymentMessageId}
              aria-live="polite"
              className={`pt-1 ${isChangeMessage ? 'min-h-12 text-xl font-bold tabular-nums' : `h-12 overflow-y-auto text-sm ${checkout.isError ? 'text-error' : ''}`}`}
            >
              {paymentMessage}
            </p>
            {/* Room is kept while the drawer is closed, so the panel does not move between choices. */}
            {checkout.pageDrawerNotice === 'open_drawer' && (
              <div className="min-h-16">{checkout.payDrawerNotice === 'open_drawer' && drawerAlert}</div>
            )}
          </form>
        </Modal>
      )}

      {/* Same form as the Register page. Sits after the Pay panel so it opens on top of it. */}
      {openDrawerDialog && (
        <Modal title={t.sales.openDrawer} onClose={() => setOpenDrawerDialog(false)} className="max-w-lg">
          <div className="pt-3">
            <OpenDrawerForm
              lastCounted={lastCounted}
              onChanged={() => {
                setOpenDrawerDialog(false);
                setServerError(null);
                setDrawerReadTick((n) => n + 1);
              }}
              onCancel={() => setOpenDrawerDialog(false)}
            />
          </div>
        </Modal>
      )}

      {/* Variant picker — one product, single-choice absolute-price variants */}
      {variantPicker && (
        <Modal
          title={t.sales.chooseVariant}
          onClose={() => setVariantPicker(null)}
          className="max-w-sm"
          actions={
            <button type="button" className="btn btn-lg" onClick={() => setVariantPicker(null)}>
              {t.common.close}
            </button>
          }
        >
          <p className="py-2 text-sm opacity-70">{variantPicker.name}</p>
          <ul className="list rounded-box border border-base-300">
            {activeVariants(variantPicker).map((variant) => (
              <li key={variant.id} className="list-row items-center">
                <div className="list-col-grow min-w-0">
                  <span className="block truncate text-sm font-medium">{variant.name}</span>
                  <span className="text-sm font-bold">{money(variant.price)}</span>
                </div>
                <QtyStepper
                  label={variant.name}
                  value={qtyByVariant.get(variant.id) ?? 0}
                  onStep={(d) => step(variantPicker, variant, d)}
                />
              </li>
            ))}
          </ul>
        </Modal>
      )}
    </div>
  );
}
