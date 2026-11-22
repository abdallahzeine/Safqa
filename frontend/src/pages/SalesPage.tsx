import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';
import { ChevronLeft, ChevronRight, LayoutGrid, Package, Search, Sparkles, Star, Tag, X } from 'lucide-react';
import { api, apiErrorMessage, activeVariants, variantLabel, type Product, type ProductVariant, type Sale } from '../api/client';
import ReceiptPreview from '../components/ReceiptPreview';
import { useToast } from '../components/Toast';
import { Async, Button, Choice, EmptyBox, Field, Modal, Panel, QtyStepper, Row } from '../components/ui';
import { useDebounced, useLoad, useShopSettings } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useCart, type CheckoutStatus, type PayMethod } from '../utils/cartStore';
import { formatMoney } from '../utils/format';
import { printAfterPaint } from '../utils/print';
import { AMOUNT_RE, EPS, isCashMissed, newClientReference, remaining, remainingClamped, toMoneyString } from '../utils/saleMath';

type CategoryFilter = string; // 'all' | 'popular' | 'new' | 'none' | `cat:${name}`

const CAT_PREFIX = 'cat:';

/**
 * Single-screen POS layout (browse left, order panel right).
 * Hick's Law, without a wizard:
 * 1. Minimize choices — 3 category cards, 3 payment options, one primary CTA.
 * 2. Chunk — category cards filter the product grid instead of one endless list.
 * 3. Progressive disclosure — grid capped at 8, "show all" on demand, receipt only after save.
 * 4. Highlight recommendation — best-sellers badged, Cash pre-selected.
 * 5. Split decisions spatially — browse vs. checkout panels, one edit location (steppers).
 */
const GRID_LIMIT = 8;
const NEW_DAYS = 30;

const categoryOf = (p: Product) => (p.category ?? '').trim();

// sale-03: direct quantity entry for cart lines. +/- kept, input commits live
// so line amount + cart total (both derived from cart) stay in sync.
function QtyInput({ value, onQtyChange, ariaLabel }: { value: number; onQtyChange: (qty: number) => void; ariaLabel: string }) {
  const [text, setText] = useState(String(value));
  const [focused, setFocused] = useState(false);

  // While typing only positive values apply; 0 (remove line) is committed on blur.
  function commit(raw: string, allowZero = false): boolean {
    if (!/^\d+$/.test(raw)) return false;
    const n = Number.parseInt(raw, 10);
    if (!Number.isSafeInteger(n)) return false;
    if (n <= 0 && !allowZero) return true;
    onQtyChange(n);
    return true;
  }

  return (
    <input
      type="number"
      min={1}
      step={1}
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
      className="input input-xs join-item w-14 px-1 text-center font-bold"
    />
  );
}

export default function SalesPage() {
  const { t, lang, dir, currency } = useLanguage();
  const { pushError, pushWarning, pushSuccess } = useToast();
  const settings = useShopSettings();
  const autoPrint = (settings.auto_print ?? '1') !== '0';
  const money = (v: string | number) => formatMoney(v, lang, currency);

  const [query, setQuery] = useState('');
  const debouncedQuery = useDebounced(query.trim(), 250);
  const [visibleCount, setVisibleCount] = useState(GRID_LIMIT);
  const [activeCat, setActiveCat] = useState<CategoryFilter>('all');
  const carouselRef = useRef<HTMLDivElement>(null);
  const [popularIds, setPopularIds] = useState<number[]>([]);
  const {
    cart,
    total,
    cartCount,
    cartQtyByVariant,
    cartQtyByProduct,
    changeQty,
    removeLine,
    clearCart,
    setCart,
    checkoutDraft,
    setCheckoutDraft,
  } = useCart();
  const { method, checkoutOpen, checkoutStatus, payAmount, customerName, clientReference, note } = checkoutDraft;
  const [variantPicker, setVariantPicker] = useState<Product | null>(null);
  const [saving, setSaving] = useState(false);
  const [lastSale, setLastSale] = useState<Sale | null>(null);
  // sale-05: Sale has no customer FK by design (customers are debt-only).
  // Keep the just-typed debt name ephemerally so the screen receipt can echo it.
  const [receiptCustomer, setReceiptCustomer] = useState('');
  // sale-06: Confirm only arms auto-print; an effect prints after `lastSale` has rendered.
  const [pendingAutoPrint, setPendingAutoPrint] = useState(false);
  const setDraft = (patch: Partial<typeof checkoutDraft>) => setCheckoutDraft((d) => ({ ...d, ...patch }));

  // Collapse the grid back to 8 on every new search.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setVisibleCount(GRID_LIMIT);
  }, [debouncedQuery]);

  const fetchPicker = useCallback(async () => {
    // Full list via `next` links so >50 products, categories, and search cover everything.
    const all = await api.allProducts({ search: debouncedQuery || undefined, ordering: 'name', is_active: true });
    // Full list only: re-attach cart lines to fresh variants (price changes, deactivated variants).
    if (!debouncedQuery) {
      const fresh = new Map<number, { product: Product; variant: ProductVariant }>();
      for (const p of all) for (const v of activeVariants(p)) fresh.set(v.id, { product: p, variant: v });
      setCart((prev) => {
        const next = prev.flatMap((l) => {
          const f = fresh.get(l.variant.id);
          return f ? [{ ...l, product: f.product, variant: f.variant }] : [];
        });
        return next.length === prev.length && next.every((l, i) => l.variant.price === prev[i].variant.price) ? prev : next;
      });
    }
    return all;
  }, [debouncedQuery, setCart]);
  const { data: products, loading: pickerLoading, error: pickerError, reload: reloadPicker } = useLoad<Product[]>(fetchPicker, []);

  // Recommendation signal: all-time best sellers. Fails silent — picker still works.
  useEffect(() => {
    let live = true;
    api
      .getSalesReport()
      .then((report) => {
        if (live) setPopularIds(report.best_sellers.slice(0, 5).map((b) => b.product_id));
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  // sale-02: while Paid-in-full is active, payAmount follows cart changes so the dialog never desyncs.
  useEffect(() => {
    if (!checkoutOpen || checkoutStatus !== 'paid') return;
    const synced = toMoneyString(total);
    if (payAmount === synced) return;
    setCheckoutDraft((d) => (d.payAmount === synced ? d : { ...d, payAmount: synced }));
  }, [total, checkoutOpen, checkoutStatus, payAmount, setCheckoutDraft]);

  // sale-06: auto-print only after the completed sale has rendered.
  useEffect(() => {
    if (!pendingAutoPrint || !lastSale) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setPendingAutoPrint(false);
    printAfterPaint();
  }, [pendingAutoPrint, lastSale]);

  const popularProducts = useMemo(() => {
    const byId = new Map(products.map((p) => [p.id, p]));
    return popularIds.map((id) => byId.get(id)).filter((p): p is Product => p !== undefined);
  }, [popularIds, products]);

  const newProducts = useMemo(() => {
    // eslint-disable-next-line react-hooks/purity
    const cutoff = Date.now() - NEW_DAYS * 24 * 60 * 60 * 1000;
    return products.filter((p) => {
      const time = new Date(p.created_at).getTime();
      return Number.isFinite(time) && time >= cutoff;
    });
  }, [products]);

  const filteredProducts = useMemo(() => {
    // A search already narrows the list on the server: never hide matches by category.
    if (debouncedQuery) return products;
    if (activeCat === 'popular') return popularProducts;
    if (activeCat === 'new') return newProducts;
    if (activeCat === 'none') return products.filter((p) => !categoryOf(p));
    if (activeCat.startsWith(CAT_PREFIX)) return products.filter((p) => categoryOf(p) === activeCat.slice(CAT_PREFIX.length));
    return products;
  }, [activeCat, debouncedQuery, popularProducts, newProducts, products]);
  const visibleProducts = filteredProducts.slice(0, visibleCount);
  const hasMore = filteredProducts.length > visibleCount;

  const slides = useMemo(() => {
    const counts = new Map<string, number>();
    for (const p of products) counts.set(categoryOf(p), (counts.get(categoryOf(p)) ?? 0) + 1);
    const uncategorized = counts.get('') ?? 0;
    const names = [...counts.keys()].filter(Boolean).sort((a, b) => a.localeCompare(b, lang));
    return [
      { id: 'all', label: t.sales.pickerTitle, count: products.length, Icon: LayoutGrid },
      { id: 'popular', label: t.reports.bestSellers, count: popularProducts.length, Icon: Star },
      { id: 'new', label: t.sales.newItems, count: newProducts.length, Icon: Sparkles },
      ...names.map((name) => ({ id: `${CAT_PREFIX}${name}`, label: name, count: counts.get(name) ?? 0, Icon: Tag })),
      ...(uncategorized > 0 ? [{ id: 'none', label: t.sales.noCategory, count: uncategorized, Icon: Package }] : []),
    ];
  }, [t, lang, products, popularProducts.length, newProducts.length]);

  const countText = (n: number) => t.historyPage.itemsCount.replace('{count}', `${n}`);

  function handleProductClick(product: Product) {
    const actives = activeVariants(product);
    if (actives.length === 0) pushError(t.messages.saveFailed);
    else if (actives.length === 1) changeQty(actives[0], product, 1);
    else setVariantPicker(product);
  }

  function handleSave() {
    if (cart.length === 0) {
      pushError(t.messages.cartEmpty);
      return;
    }
    // Paid in full by default. Fresh idempotency key per attempt — reused on retry.
    setDraft({
      checkoutStatus: 'paid',
      payAmount: toMoneyString(total),
      customerName: '',
      clientReference: newClientReference(),
      checkoutOpen: true,
    });
  }

  function handleCheckoutStatusChange(next: CheckoutStatus) {
    setCheckoutDraft((d) => ({
      ...d,
      checkoutStatus: next,
      payAmount: next === 'paid' ? toMoneyString(total) : next === 'debt' ? '0.00' : d.payAmount,
    }));
  }

  async function handleConfirmCheckout() {
    const trimmed = payAmount.trim();
    if (!AMOUNT_RE.test(trimmed)) {
      pushError(t.messages.invalidPrice);
      return;
    }
    const paid = Number.parseFloat(trimmed);
    if (!Number.isFinite(paid) || paid < 0 || paid > total + EPS) {
      pushError(t.messages.amountExceeds);
      return;
    }
    const remainingAmt = remaining(total, paid);
    if (remainingAmt > 0 && customerName.trim().length === 0) {
      pushError(t.checkout.customerRequired);
      return;
    }
    // sale-05: capture before clearCart() resets the checkout draft.
    const nameForReceipt = remainingAmt > 0 ? customerName.trim() : '';
    setSaving(true);
    // Reuse the attempt key on retry so backend idempotency can dedupe clicks.
    const attemptReference = clientReference || newClientReference();
    if (!clientReference) setDraft({ clientReference: attemptReference });
    try {
      const sale = await api.createSale(
        cart.map((l) => ({ variant: l.variant.id, quantity: l.quantity })),
        {
          status: remainingAmt <= 0 ? 'paid' : checkoutStatus === 'debt' ? 'debt' : 'partial',
          method,
          amount_paid: toMoneyString(paid),
          client_reference: attemptReference,
          ...(remainingAmt > 0 ? { customer_name: customerName.trim() } : {}),
          ...(note.trim() ? { notes: note.trim() } : {}),
        },
      );
      setLastSale(sale);
      setReceiptCustomer(nameForReceipt);
      clearCart();
      pushSuccess(t.messages.saleSaved.replace('{order}', `${sale.order_number}`));
      if (isCashMissed(sale.cash_attached)) pushWarning(t.messages.cashMissed);
      if (autoPrint) setPendingAutoPrint(true);
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
    } finally {
      setSaving(false);
    }
  }

  function handleNewSale() {
    // Keep the cart: the next customer's items may already be in it.
    setLastSale(null);
    setPendingAutoPrint(false);
    setReceiptCustomer('');
  }

  function scrollCarousel(direction: 1 | -1) {
    const el = carouselRef.current;
    if (!el) return;
    el.scrollBy({ left: direction * Math.round(el.clientWidth * 0.8) * (dir === 'rtl' ? -1 : 1), behavior: 'smooth' });
  }

  // Mouse drag-to-scroll for the carousel (touch swipes natively).
  // A real drag swallows the trailing click so cards aren't selected mid-swipe.
  function onCarouselPointerDown(e: ReactPointerEvent<HTMLDivElement>) {
    if (e.pointerType !== 'mouse' || e.button !== 0) return;
    const el = carouselRef.current;
    if (!el) return;
    const startX = e.clientX;
    const startScroll = el.scrollLeft;
    const factor = dir === 'rtl' ? -1 : 1;
    let moved = false;
    const onMove = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      if (Math.abs(dx) <= 6) return;
      moved = true;
      el.scrollLeft = startScroll - dx * factor;
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
      if (!moved) return;
      const suppress = (ev: MouseEvent) => {
        ev.stopPropagation();
        ev.preventDefault();
      };
      window.addEventListener('click', suppress, { capture: true, once: true });
      window.setTimeout(() => window.removeEventListener('click', suppress, { capture: true }), 0);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  }

  const [StartChevron, EndChevron] = dir === 'rtl' ? [ChevronRight, ChevronLeft] : [ChevronLeft, ChevronRight];
  const priceRange = (actives: ProductVariant[], fallback: string) => {
    if (actives.length === 0) return money(fallback);
    const prices = actives.map((v) => Number.parseFloat(v.price));
    const [low, high] = [Math.min(...prices), Math.max(...prices)];
    return low === high ? money(low) : `${money(low)} – ${money(high)}`;
  };
  const payingPart = checkoutStatus !== 'paid' || (Number.parseFloat(payAmount) || 0) < total;

  return (
    <div className="grid items-start gap-6 xl:grid-cols-[minmax(0,1fr)_340px]">
      {/* Browse panel */}
      <div className="flex min-w-0 flex-col gap-4">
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

        {/* Category carousel — swipe or arrows, one chunk at a time */}
        <div className="flex items-center gap-2">
          <button type="button" aria-label={t.sales.previous} onClick={() => scrollCarousel(-1)} className="btn btn-circle btn-ghost btn-sm">
            <StartChevron aria-hidden="true" className="size-4" />
          </button>
          <div
            ref={carouselRef}
            onPointerDown={onCarouselPointerDown}
            className="carousel carousel-start flex-1 cursor-grab gap-3 rounded-box select-none active:cursor-grabbing"
          >
            {slides.map(({ id, label, count, Icon }) => (
              <div key={id} className="carousel-item w-2/5 sm:w-1/4">
                <button
                  type="button"
                  aria-pressed={activeCat === id}
                  onClick={() => setActiveCat(id)}
                  className={`card card-sm w-full text-start transition-colors ${activeCat === id ? 'card-border border-primary bg-primary/5' : 'bg-base-200'}`}
                >
                  <div className="card-body">
                    <Icon aria-hidden="true" className="size-5 opacity-70" />
                    <span className="truncate font-bold sm:text-base">{label}</span>
                    <span className="text-xs opacity-60">{countText(count)}</span>
                  </div>
                </button>
              </div>
            ))}
          </div>
          <button type="button" aria-label={t.sales.next} onClick={() => scrollCarousel(1)} className="btn btn-circle btn-ghost btn-sm">
            <EndChevron aria-hidden="true" className="size-4" />
          </button>
        </div>

        {/* Product grid with inline steppers */}
        <Async
          loading={pickerLoading}
          error={pickerError}
          onRetry={() => void reloadPicker()}
          empty={filteredProducts.length === 0}
          emptyText={t.common.noResults}
          rows={4}
        >
          <div className="grid grid-cols-2 gap-3 md:grid-cols-3 2xl:grid-cols-4">
            {visibleProducts.map((product) => {
              const actives = activeVariants(product);
              const qty = cartQtyByProduct.get(product.id) ?? 0;
              const rank = popularIds.indexOf(product.id);
              const single = actives.length === 1 ? actives[0] : null;
              return (
                <div
                  key={product.id}
                  title={t.sales.cardHint}
                  onClick={() => handleProductClick(product)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    // Per-variant decrement only: multi-variant cards use the picker instead.
                    if (single) changeQty(single, product, -1);
                  }}
                  className={`card card-sm cursor-pointer select-none ${qty > 0 ? 'card-border border-primary' : 'bg-base-200'}`}
                >
                  <div className="card-body">
                    <div className="flex min-h-10 flex-col gap-1.5">
                      {rank !== -1 && <span className="badge badge-primary badge-sm">★ #{rank + 1}</span>}
                      <p className="line-clamp-2 font-medium leading-tight">{product.name}</p>
                      {actives.length > 1 && <p className="line-clamp-1 text-xs opacity-60">{actives.map((v) => v.name).join(' · ')}</p>}
                    </div>
                    <p className="text-base font-bold">{priceRange(actives, product.price)}</p>
                    <div className="card-actions justify-end">
                      {actives.length === 0 ? (
                        <span className="badge badge-ghost badge-sm">{t.common.noResults}</span>
                      ) : single ? (
                        <QtyStepper
                          label={product.name}
                          value={cartQtyByVariant.get(single.id) ?? 0}
                          onStep={(d) => changeQty(single, product, d)}
                        />
                      ) : (
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={(e) => {
                            e.stopPropagation();
                            setVariantPicker(product);
                          }}
                        >
                          {t.sales.chooseVariant}
                          <span className="badge badge-sm">{qty}</span>
                        </button>
                      )}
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
                className="btn btn-ghost btn-sm"
                onClick={() => setVisibleCount(hasMore ? filteredProducts.length : GRID_LIMIT)}
              >
                {hasMore ? t.sales.showAll : t.sales.showLess}
              </button>
            </div>
          )}
        </Async>
      </div>

      {/* Order panel */}
      <aside className="flex min-w-0 flex-col gap-4 xl:sticky xl:top-4">
        <Panel title={t.sales.cartTitle} actions={cartCount > 0 && <span className="badge badge-primary">{cartCount}</span>}>
          {cart.length === 0 ? (
            <EmptyBox message={t.sales.emptyCart} />
          ) : (
            <ul className="list max-h-64 overflow-y-auto rounded-box bg-base-100">
              {cart.map((line) => {
                const label = variantLabel(line.product.name, line.variant.name);
                return (
                  <li key={line.variant.id} className="list-row items-center gap-2 p-2 text-sm">
                    <div className="list-col-grow min-w-0">
                      <span className="block truncate font-medium">{label}</span>
                      <QtyStepper small label={label} value={line.quantity} onStep={(d) => changeQty(line.variant, line.product, d)}>
                        <QtyInput
                          value={line.quantity}
                          ariaLabel={`${t.forms.quantity} ${label}`}
                          onQtyChange={(next) =>
                            next <= 0
                              ? removeLine(line.variant.id)
                              : setCart((prev) => prev.map((l) => (l.variant.id === line.variant.id ? { ...l, quantity: next } : l)))
                          }
                        />
                      </QtyStepper>
                    </div>
                    <span className="font-bold">{money(Number.parseFloat(line.variant.price) * line.quantity)}</span>
                    <button type="button" aria-label={`${t.common.delete} ${label}`} className="btn btn-square btn-ghost btn-xs" onClick={() => removeLine(line.variant.id)}>
                      <X aria-hidden="true" className="size-4" />
                    </button>
                  </li>
                );
              })}
            </ul>
          )}

          <div className="flex flex-col gap-2 border-t border-dashed border-base-300 pt-3 text-sm">
            <Row label={t.sales.subtotal}>{money(total)}</Row>
            <Row label={t.sales.total} className="text-lg">
              {money(total)}
            </Row>
          </div>

          {/* Payment — 3 options, Cash pre-selected */}
          <Field label={t.forms.method}>
            <Choice<PayMethod>
              value={method}
              onChange={(id) => setDraft({ method: id })}
              className="w-full"
              itemClass="btn-sm flex-1"
              options={[
                { id: 'cash', label: t.status.cash },
                { id: 'card', label: t.status.card },
                { id: 'other', label: t.status.other },
              ]}
            />
          </Field>

          <div className="card-actions flex-col">
            <Button className="btn-primary btn-block btn-lg" loading={saving} disabled={cart.length === 0} onClick={handleSave}>
              {t.actions.saveSale}
            </Button>
            {cart.length > 0 && (
              <button type="button" className="btn btn-ghost btn-sm btn-block" disabled={saving} onClick={() => clearCart()}>
                {t.actions.clearCart}
              </button>
            )}
          </div>
        </Panel>

        {/* Receipt disclosed only after a sale */}
        {lastSale && (
          <Panel title={`${t.sales.lastSale} #${lastSale.order_number}`}>
            <ReceiptPreview
              sale={lastSale}
              shopName={settings.shop_name || t.appName}
              header={settings.receipt_header ?? ''}
              footer={settings.receipt_footer ?? ''}
              customerName={receiptCustomer}
            />
            <div className="card-actions grid grid-cols-2">
              <button type="button" className="btn btn-sm" onClick={printAfterPaint}>
                {t.common.print}
              </button>
              <button type="button" className="btn btn-primary btn-sm" onClick={handleNewSale}>
                {t.actions.newSale}
              </button>
            </div>
          </Panel>
        )}
      </aside>

      {/* Checkout dialog — Paid / Partial / Debt with method, amount, customer */}
      {checkoutOpen && (
        <Modal
          title={t.checkout.title}
          onClose={() => setDraft({ checkoutOpen: false })}
          className="max-w-md"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={saving} onClick={() => setDraft({ checkoutOpen: false })}>
                {t.common.cancel}
              </button>
              <Button className="btn-primary btn-sm" loading={saving} onClick={() => void handleConfirmCheckout()}>
                {t.checkout.confirmSale}
              </Button>
            </>
          }
        >
          <p className="py-2 text-sm opacity-70">
            {t.sales.total}: <b>{money(total)}</b>
          </p>
          <Field label={t.checkout.status}>
            <Choice<CheckoutStatus>
              value={checkoutStatus}
              onChange={handleCheckoutStatusChange}
              className="w-full"
              itemClass="btn-sm flex-1"
              options={[
                { id: 'paid', label: t.checkout.paid },
                { id: 'partial', label: t.checkout.partial },
                { id: 'debt', label: t.checkout.debt },
              ]}
            />
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label={t.checkout.amountPaid}>
              <input
                type="number"
                min="0"
                max={total}
                step="0.01"
                className="input input-sm w-full"
                value={payAmount}
                disabled={checkoutStatus === 'debt'}
                readOnly={checkoutStatus === 'paid'}
                onChange={(e) => setDraft({ payAmount: e.target.value })}
              />
            </Field>
            <Field label={t.checkout.remaining}>
              <input
                readOnly
                tabIndex={-1}
                className="input input-sm w-full font-bold"
                value={money(remainingClamped(total, Number.parseFloat(payAmount) || 0))}
              />
            </Field>
          </div>
          {payingPart && (
            <Field label={t.checkout.customerName}>
              <input
                type="text"
                className="input input-sm w-full"
                placeholder={t.checkout.customerPlaceholder}
                value={customerName}
                onChange={(e) => setDraft({ customerName: e.target.value })}
              />
            </Field>
          )}
          <Field label={t.checkout.note}>
            <textarea
              className="textarea textarea-sm w-full"
              rows={2}
              placeholder={t.checkout.notePlaceholder}
              value={note}
              onChange={(e) => setDraft({ note: e.target.value })}
            />
          </Field>
        </Modal>
      )}

      {/* Variant picker — one product, single-choice absolute-price variants */}
      {variantPicker && (
        <Modal
          title={t.sales.chooseVariant}
          onClose={() => setVariantPicker(null)}
          className="max-w-sm"
          actions={
            <button type="button" className="btn" onClick={() => setVariantPicker(null)}>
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
                  value={cartQtyByVariant.get(variant.id) ?? 0}
                  onStep={(d) => changeQty(variant, variantPicker, d)}
                />
              </li>
            ))}
          </ul>
        </Modal>
      )}
    </div>
  );
}
