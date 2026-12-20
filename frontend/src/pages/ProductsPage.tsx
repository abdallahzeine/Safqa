import { useCallback, useMemo, useState } from 'react';
import { X } from 'lucide-react';
import { api, apiErrorCode, errorMessage, type Product } from '../api/client';
import { DesktopInvokeError } from '../api/desktopInvoke';
import { useAuth } from '../auth/AuthContext';
import { Banner } from '../components/Banner';
import { useBanner } from '../components/useBanner';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Badge, Button, Field, Modal, TableBox } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import type { Language } from '../i18n/types';
import { formatDay } from '../utils/dates';
import { formatCents, formatMoney } from '../utils/format';
import { wireToCents } from '../utils/money';
import {
  buildProductSave,
  formFromProduct,
  mergeProtected,
  type ProductForm,
  type ProductFormErrorKey,
  type ProductFormErrors,
  type VariantForm,
} from '../utils/productForm';

type OrderingKey = 'name' | 'price' | 'created_at';
type Ordering = OrderingKey | `-${OrderingKey}`;

// Unicode isolates (FSI, PDI): keep a name in its own direction inside a sentence of the other language.
const NAME_START = String.fromCharCode(0x2068);
const NAME_END = String.fromCharCode(0x2069);
// The longest product name Rust accepts.
const MAX_NAME_LENGTH = 80;

const NO_ERRORS: ProductFormErrors = {};

const newRow = (): VariantForm => ({ id: null, name: '', price: '', is_active: true });
const emptyForm = (): ProductForm => ({ id: null, name: '', category: '', is_active: true, variants: [newRow()] });

/** The sold sizes Rust refused to drop, from a `protected_history` reply. Empty for any other error. */
function protectedVariantIds(err: unknown): number[] {
  if (!(err instanceof DesktopInvokeError)) return [];
  const { failure } = err;
  if (failure.kind !== 'backend' || failure.error.code !== 'protected_history') return [];
  return failure.error.details?.variant_ids ?? [];
}

/** The message for a name Rust refused (`duplicate_name`, `name_too_long`). Null for any other error. */
function nameRefusal(err: unknown, texts: { duplicate_name: string; name_too_long: string }): string | null {
  if (!(err instanceof DesktopInvokeError)) return null;
  const { failure } = err;
  if (failure.kind !== 'backend') return null;
  const { error } = failure;
  if (error.code === 'duplicate_name') {
    return texts.duplicate_name.replace('{name}', () => `${NAME_START}${error.details.name}${NAME_END}`);
  }
  if (error.code === 'name_too_long') return texts.name_too_long;
  return null;
}

/** True when Rust refused to turn a product on because it has no sizes (a `validation` reply about `variants`). */
function needsSize(err: unknown): boolean {
  if (!(err instanceof DesktopInvokeError)) return false;
  const { failure } = err;
  return failure.kind === 'backend' && failure.error.code === 'validation' && failure.error.fields?.variants !== undefined;
}

function variantPriceText(product: Product, lang: Language, currency: string): string {
  const prices = product.variants
    .filter((v) => v.is_active)
    .map((v) => wireToCents(v.price))
    .sort((a, b) => a - b);
  if (prices.length === 0) return formatMoney(product.price, lang, currency);
  const low = prices[0];
  const high = prices[prices.length - 1];
  if (low === high) return formatCents(low, lang, currency);
  return `${formatCents(low, lang, currency)} – ${formatCents(high, lang, currency)}`;
}

function variantNamesText(product: Product): string {
  return product.variants
    .filter((v) => v.is_active)
    .map((v) => v.name)
    .join(' · ');
}

export default function ProductsPage() {
  const { t, lang, currency } = useLanguage();
  const { settings } = useShopSettings();
  const { isAdmin } = useAuth();
  const { showError, showWarning, clearError } = useBanner();
  const emptyMessage = useEmptyText();
  const [search, setSearch] = useState('');
  const debouncedSearch = useDebounced(search.trim());
  const [ordering, setOrdering] = useState<Ordering>('name');
  const [categoryFilter, setCategoryFilter] = useState('');
  // editing === undefined → form closed, null → new product.
  const [editing, setEditing] = useState<Product | null | undefined>(undefined);
  const [form, setForm] = useState<ProductForm>(emptyForm);
  // Errors appear after the first Save press, then follow the form as it is fixed.
  const [showErrors, setShowErrors] = useState(false);
  // What Rust said about the name (already used, too long). Shown at the name box until the name changes.
  const [rustNameError, setRustNameError] = useState<string | null>(null);
  // Any other message about the open product form, said inside it (a banner on the page would sit behind the dialog).
  const [formMessage, setFormMessage] = useState<{ kind: 'error' | 'warning'; text: string } | null>(null);
  // Sold sizes the owner has to agree to hide (null → no question open).
  const [protectedIds, setProtectedIds] = useState<number[] | null>(null);
  const [deleting, setDeleting] = useState<Product | null>(null);
  // A product that was sold before: the owner has to agree to hide it instead of deleting it.
  const [blocked, setBlocked] = useState<Product | null>(null);
  // Why Rust refused to hide it, said inside that question.
  const [blockedError, setBlockedError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const fetchProducts = useCallback(
    () =>
      api.allProducts({
        search: debouncedSearch || undefined,
        ordering,
        category: categoryFilter || undefined,
      }),
    [debouncedSearch, ordering, categoryFilter],
  );
  const { data: products, loading, error, reload } = useLoad<Product[]>(fetchProducts, []);
  // Category options for the filter: one small fetch of every product (offline shop scale).
  const allProducts = useLoad<Product[]>(useCallback(() => api.allProducts({ ordering: 'name' }), []), []);

  const categoryOptions = useMemo(() => {
    const names = [...allProducts.data, ...products].map((p) => p.category.trim()).filter(Boolean);
    return [...new Set(names)].sort();
  }, [allProducts.data, products]);

  const hasFilter = debouncedSearch !== '' || categoryFilter !== '';

  // One list: products that are on first, turned-off ones greyed at the bottom. Each group keeps the chosen order.
  const listed = useMemo(
    () => [...products.filter((p) => p.is_active), ...products.filter((p) => !p.is_active)],
    [products],
  );

  const saveCheck = useMemo(() => buildProductSave(form), [form]);
  const errors = showErrors && !saveCheck.ok ? saveCheck.errors : NO_ERRORS;
  const errorText = (key: ProductFormErrorKey | undefined): string | null => (key === undefined ? null : t.productForm[key]);
  const nameMessage = errors.name ? errorText(errors.name) : rustNameError;

  function openForm(product: Product | null) {
    setEditing(product);
    setForm(product ? formFromProduct(product) : emptyForm());
    setShowErrors(false);
    setRustNameError(null);
    setFormMessage(null);
    setProtectedIds(null);
  }

  function toggleOrdering(key: OrderingKey) {
    setOrdering((current) => (current === key ? `-${key}` : key));
  }

  function sortHeader(key: OrderingKey, label: string) {
    const arrow = ordering === key ? ' ▲' : ordering === `-${key}` ? ' ▼' : '';
    return (
      <th>
        <button type="button" className="btn btn-ghost btn-xs -ms-2 text-sm font-bold" onClick={() => toggleOrdering(key)}>
          {label}
          {arrow}
        </button>
      </th>
    );
  }

  function setVariantRow(index: number, patch: Partial<VariantForm>) {
    setForm((f) => ({ ...f, variants: f.variants.map((row, i) => (i === index ? { ...row, ...patch } : row)) }));
  }

  const reloadAll = () => Promise.all([reload(), allProducts.reload()]);

  /**
   * Run a change, then reload the lists: the changed list is the confirmation. Returns true on success.
   * A refusal goes to `onError`: the red banner on the page, unless a dialog is open and says it itself.
   */
  async function run(action: () => Promise<unknown>, onError: (message: string) => void = showError) {
    setBusy(true);
    clearError();
    try {
      await action();
      await reloadAll();
      return true;
    } catch (err) {
      onError(needsSize(err) ? t.products.needsSizeToTurnOn : errorMessage(err, t));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function handleSubmit(event: React.FormEvent) {
    event.preventDefault();
    setShowErrors(true);
    if (!saveCheck.ok) return;
    const { input } = saveCheck;

    setBusy(true);
    setFormMessage(null);
    clearError();
    try {
      await api.productSave(input);
      setEditing(undefined);
      await reloadAll();
    } catch (err) {
      // A size that was sold before cannot be dropped. Ask; send nothing until the owner agrees.
      const ids = protectedVariantIds(err);
      const refusedName = nameRefusal(err, t.productForm);
      if (ids.length > 0) setProtectedIds(ids);
      else if (refusedName !== null) setRustNameError(refusedName);
      else setFormMessage({ kind: 'error', text: errorMessage(err, t) });
    } finally {
      setBusy(false);
    }
  }

  /** The owner agreed: hide each sold size, then show the form again with those sizes switched off. */
  async function handleHideSizes() {
    const ids = protectedIds;
    const productId = form.id;
    if (ids === null || productId === null) return;
    setBusy(true);
    setFormMessage(null);
    try {
      for (const id of ids) await api.variantDelete(id, true);
      const reloaded = (await api.allProducts()).find((p) => p.id === productId);
      if (reloaded === undefined) throw new DesktopInvokeError({ kind: 'backend', error: { code: 'not_found', message: 'Product was not found.' } });
      setForm((current) => mergeProtected(current, reloaded, ids));
      setFormMessage({ kind: 'warning', text: t.productForm.protectedDone });
    } catch (err) {
      setFormMessage({ kind: 'error', text: errorMessage(err, t) });
    } finally {
      setProtectedIds(null);
      setBusy(false);
      void reloadAll();
    }
  }

  async function handleDelete() {
    if (!deleting) return;
    const target = deleting;
    setBusy(true);
    clearError();
    try {
      const result = await api.deleteProduct(target.id);
      // Gone from the list is the confirmation. Kept but hidden is not what was asked for, so that is said.
      if (!result.deleted) showWarning(t.productForm.productHidden);
      await reloadAll();
    } catch (err) {
      if (apiErrorCode(err) === 'protected_history') {
        setBlockedError(null);
        setBlocked(target);
      } else showError(errorMessage(err, t));
    } finally {
      setDeleting(null);
      setBusy(false);
    }
  }

  async function handleHideProduct() {
    if (!blocked) return;
    const target = blocked;
    setBlockedError(null);
    // The owner chose to hide it, and the greyed row is the confirmation.
    const hidden = await run(() => api.deleteProduct(target.id, true), setBlockedError);
    if (hidden) setBlocked(null);
  }

  const protectedNames =
    protectedIds === null || !editing
      ? ''
      : editing.variants
          .filter((v) => protectedIds.includes(v.id))
          .map((v) => v.name)
          .join(' · ');

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center gap-3">
        <input
          type="search"
          className="input flex-1 sm:max-w-xs"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder={`${t.common.search}…`}
          aria-label={t.common.search}
        />
        <select className="select w-auto" value={categoryFilter} onChange={(e) => setCategoryFilter(e.target.value)} aria-label={t.forms.category}>
          <option value="">{t.products.allCategories}</option>
          {categoryOptions.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        {isAdmin && (
          <button type="button" className="btn btn-primary ms-auto" onClick={() => openForm(null)}>
            {t.actions.addProduct}
          </button>
        )}
      </div>

      <Async
        loading={loading}
        error={error}
        onRetry={() => void reload()}
        empty={listed.length === 0}
        emptyText={emptyMessage('products', hasFilter)}
        rows={6}
      >
        <TableBox>
          <table className="table table-zebra">
            <thead>
              <tr>
                {sortHeader('name', t.tables.product)}
                <th>{t.forms.category}</th>
                {sortHeader('price', t.tables.price)}
                <th>{t.tables.status}</th>
                {sortHeader('created_at', t.tables.date)}
                {isAdmin && <th className="text-end">{t.tables.actions}</th>}
              </tr>
            </thead>
            <tbody>
              {listed.map((product) => (
                // A turned-off product is greyed (its text only, so the Turn on button stays clear).
                <tr key={product.id} className={product.is_active ? '' : 'text-base-content/50'}>
                  <td className="font-medium">
                    {product.name}
                    <span className="block text-xs opacity-60">{variantNamesText(product)}</span>
                  </td>
                  <td className="whitespace-nowrap">{product.category || '—'}</td>
                  <td className="whitespace-nowrap">{variantPriceText(product, lang, currency)}</td>
                  <td>
                    <Badge code={product.is_active ? 'active' : 'inactive'}>
                      {product.is_active ? t.status.active : t.status.inactive}
                    </Badge>
                  </td>
                  <td className="whitespace-nowrap text-xs opacity-70"><bdi dir="ltr">{formatDay(product.created_at, settings.timeZone)}</bdi></td>
                  {isAdmin && (
                    <td>
                      <div className="flex justify-end gap-2">
                        <button type="button" className="btn btn-ghost btn-sm" onClick={() => openForm(product)}>
                          {t.common.edit}
                        </button>
                        <button
                          type="button"
                          className={`btn btn-ghost btn-sm ${product.is_active ? 'text-warning' : 'text-success'}`}
                          disabled={busy}
                          onClick={() => void run(() => api.productSetActive(product.id, !product.is_active))}
                        >
                          {product.is_active ? t.actions.deactivateProduct : t.actions.activateProduct}
                        </button>
                        <button type="button" className="btn btn-ghost btn-sm text-error" disabled={busy} onClick={() => setDeleting(product)}>
                          {t.common.delete}
                        </button>
                      </div>
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </TableBox>
      </Async>

      {editing !== undefined && (
        <Modal title={editing ? t.actions.editProduct : t.actions.addProduct} onClose={() => setEditing(undefined)}>
          <form onSubmit={handleSubmit} className="mt-2 flex flex-col gap-2" noValidate>
            {formMessage !== null && (
              <Banner kind={formMessage.kind} onClose={() => setFormMessage(null)}>
                {formMessage.text}
              </Banner>
            )}
            <Field label={t.forms.name} hint={nameMessage && <span className="text-error">{nameMessage}</span>}>
              <input
                type="text"
                className={`input w-full ${nameMessage ? 'input-error' : ''}`}
                value={form.name}
                onChange={(e) => {
                  setRustNameError(null);
                  setForm((f) => ({ ...f, name: e.target.value }));
                }}
                maxLength={MAX_NAME_LENGTH}
                aria-invalid={nameMessage !== null}
              />
            </Field>
            <Field label={t.forms.category}>
              <input type="text" className="input w-full" value={form.category} onChange={(e) => setForm((f) => ({ ...f, category: e.target.value }))} maxLength={100} />
            </Field>
            <fieldset className="fieldset" aria-labelledby="product-variants-heading">
              <div className="flex items-center justify-between">
                <span id="product-variants-heading" className="fieldset-legend">{t.products.variants}</span>
                <button type="button" className="btn btn-ghost btn-xs" onClick={() => setForm((f) => ({ ...f, variants: [...f.variants, newRow()] }))}>
                  + {t.products.addVariant}
                </button>
              </div>
              <ul className="divide-y divide-base-300 rounded-box border border-base-300 bg-base-100">
                {form.variants.map((row, index) => {
                  const nameError = errors[`variants.${index}.name`];
                  const priceError = errors[`variants.${index}.price`];
                  return (
                    <li key={row.id ?? `new-${index}`} className={`flex items-start gap-2 p-2.5 ${row.is_active ? '' : 'opacity-60'}`}>
                      <div className="flex min-w-0 flex-1 flex-col gap-1">
                        <input
                          type="text"
                          className={`input input-sm w-full ${nameError ? 'input-error' : ''}`}
                          value={row.name}
                          onChange={(e) => setVariantRow(index, { name: e.target.value })}
                          placeholder={t.forms.variant}
                          maxLength={100}
                          aria-label={t.forms.variant}
                          aria-invalid={nameError !== undefined}
                        />
                        {/* A size hidden because it was sold before keeps its place, marked as turned off. */}
                        {!row.is_active && <span className="badge badge-ghost badge-sm self-start">{t.productForm.sizeOff}</span>}
                        {nameError && <span className="text-xs text-error">{errorText(nameError)}</span>}
                      </div>
                      <div className="flex w-28 shrink-0 flex-col gap-1">
                        <input
                          type="text"
                          inputMode="decimal"
                          className={`input input-sm w-full tabular-nums ${priceError ? 'input-error' : ''}`}
                          value={row.price}
                          onChange={(e) => setVariantRow(index, { price: e.target.value })}
                          placeholder={t.forms.price}
                          aria-label={t.forms.price}
                          aria-invalid={priceError !== undefined}
                        />
                        {priceError && <span className="text-xs text-error">{errorText(priceError)}</span>}
                      </div>
                      <input
                        type="checkbox"
                        className="toggle toggle-sm mt-1.5 shrink-0"
                        checked={row.is_active}
                        onChange={(e) => setVariantRow(index, { is_active: e.target.checked })}
                        aria-label={`${row.name || index + 1} ${t.productForm.sizeForSale}`}
                      />
                      {form.variants.length > 1 && (
                        <button
                          type="button"
                          className="btn btn-square btn-ghost btn-xs mt-1 shrink-0 text-error"
                          onClick={() => setForm((f) => ({ ...f, variants: f.variants.filter((_, i) => i !== index) }))}
                          aria-label={`${t.common.delete} ${row.name || index + 1}`}
                        >
                          <X aria-hidden="true" className="size-4" />
                        </button>
                      )}
                    </li>
                  );
                })}
              </ul>
              {form.variants.length === 1 && <p className="mt-1 text-xs opacity-70">{t.productForm.lastSize}</p>}
              {errors.variants && <p className="label whitespace-normal text-error">{errorText(errors.variants)}</p>}
            </fieldset>
            {editing && (
              <label className="label gap-3 py-2 text-base-content">
                <input type="checkbox" className="toggle toggle-sm" checked={form.is_active} onChange={(e) => setForm((f) => ({ ...f, is_active: e.target.checked }))} />
                {t.forms.active}
              </label>
            )}
            <div className="modal-action">
              <button type="button" className="btn" onClick={() => setEditing(undefined)} disabled={busy}>
                {t.common.cancel}
              </button>
              <Button type="submit" className="btn-primary" loading={busy}>
                {t.common.save}
              </Button>
            </div>
          </form>
        </Modal>
      )}

      {protectedIds !== null && (
        <Modal
          title={t.actions.editProduct}
          onClose={() => setProtectedIds(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn" disabled={busy} onClick={() => setProtectedIds(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-warning" loading={busy} onClick={() => void handleHideSizes()}>
                {t.productForm.hideAction}
              </Button>
            </>
          }
        >
          <p className="py-4">{t.productForm.protectedConfirm}</p>
          {protectedNames && <p className="font-medium opacity-70">{protectedNames}</p>}
        </Modal>
      )}

      {deleting && (
        <Modal
          title={t.actions.deleteProduct}
          onClose={() => setDeleting(null)}
          actions={
            <>
              <button type="button" className="btn" onClick={() => setDeleting(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error" loading={busy} onClick={() => void handleDelete()}>
                {t.common.delete}
              </Button>
            </>
          }
        >
          <p className="py-4">{t.messages.deleteProductConfirm}</p>
          <p className="font-medium opacity-70">{deleting.name}</p>
        </Modal>
      )}

      {blocked && (
        <Modal
          title={t.actions.deleteProduct}
          onClose={() => setBlocked(null)}
          actions={
            <>
              <button type="button" className="btn" onClick={() => setBlocked(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-warning" loading={busy} onClick={() => void handleHideProduct()}>
                {t.productForm.hideAction}
              </Button>
            </>
          }
        >
          <div role="alert" className="alert alert-warning alert-soft my-4 text-sm">
            {t.productForm.productProtectedConfirm}
          </div>
          <p className="font-medium opacity-70">{blocked.name}</p>
          {blockedError !== null && (
            <div className="mt-3">
              <Banner kind="error" onClose={() => setBlockedError(null)}>
                {blockedError}
              </Banner>
            </div>
          )}
        </Modal>
      )}
    </div>
  );
}
