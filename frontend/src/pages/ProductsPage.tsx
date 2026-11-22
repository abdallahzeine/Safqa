import { useCallback, useMemo, useState } from 'react';
import { X } from 'lucide-react';
import { api, apiErrorMessage, type Product } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useToast } from '../components/Toast';
import { Async, Badge, Button, Field, Modal, TableBox } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import type { Language } from '../i18n/types';
import { formatDate, formatMoney } from '../utils/format';
import { isPositiveAmount } from '../utils/saleMath';

type OrderingKey = 'name' | 'price' | 'created_at';
type StatusFilter = 'active' | 'all' | 'inactive';

interface VariantRow {
  id?: number;
  name: string;
  price: string;
  is_active: boolean;
}

interface FormState {
  name: string;
  category: string;
  is_active: boolean;
  variants: VariantRow[];
}

const EMPTY_ROW: VariantRow = { name: '', price: '', is_active: true };
const EMPTY_FORM: FormState = { name: '', category: '', is_active: true, variants: [EMPTY_ROW] };

function variantPriceText(product: Product, lang: Language, currency: string): string {
  const list = (product.variants ?? [])
    .filter((v) => v.is_active)
    .sort((a, b) => Number.parseFloat(a.price) - Number.parseFloat(b.price));
  if (list.length === 0) return formatMoney(product.price, lang, currency);
  const low = list[0].price;
  const high = list[list.length - 1].price;
  if (Number.parseFloat(low) === Number.parseFloat(high)) return formatMoney(low, lang, currency);
  return `${formatMoney(low, lang, currency)} – ${formatMoney(high, lang, currency)}`;
}

function variantNamesText(product: Product): string {
  return (product.variants ?? [])
    .filter((v) => v.is_active)
    .map((v) => v.name)
    .join(' · ');
}

function toForm(product: Product): FormState {
  const variants = (product.variants ?? []).length
    ? [...(product.variants ?? [])]
        .sort((a, b) => a.sort_order - b.sort_order || a.id - b.id)
        .map((v) => ({ id: v.id, name: v.name, price: v.price, is_active: v.is_active }))
    : [{ name: 'Standard', price: product.price, is_active: true }];
  return { name: product.name, category: product.category ?? '', is_active: product.is_active, variants };
}

export default function ProductsPage() {
  const { t, lang, currency } = useLanguage();
  const { isAdmin } = useAuth();
  const { pushError, pushSuccess, pushWarning } = useToast();
  const [search, setSearch] = useState('');
  const debouncedSearch = useDebounced(search.trim());
  const [ordering, setOrdering] = useState('name');
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('active');
  const [categoryFilter, setCategoryFilter] = useState('');
  // editing === undefined → form closed, null → new product.
  const [editing, setEditing] = useState<Product | null | undefined>(undefined);
  const [form, setForm] = useState<FormState>(EMPTY_FORM);
  const [deleting, setDeleting] = useState<Product | null>(null);
  const [blocked, setBlocked] = useState<Product | null>(null);
  const [busy, setBusy] = useState(false);

  const fetchProducts = useCallback(
    () =>
      api.allProducts({
        search: debouncedSearch || undefined,
        ordering,
        category: categoryFilter || undefined,
        is_active: statusFilter === 'all' ? undefined : statusFilter === 'active',
      }),
    [debouncedSearch, ordering, categoryFilter, statusFilter],
  );
  const { data: products, loading, error, reload } = useLoad<Product[]>(fetchProducts, []);
  // Category options for the filter — one small fetch on mount (offline shop scale).
  const allProducts = useLoad<Product[]>(useCallback(() => api.allProducts({ ordering: 'name' }), []), []);

  const categoryOptions = useMemo(() => {
    const names = [...allProducts.data, ...products].map((p) => p.category.trim()).filter(Boolean);
    return [...new Set(names)].sort();
  }, [allProducts.data, products]);

  const hasFilter = debouncedSearch !== '' || categoryFilter !== '' || statusFilter !== 'active';

  function openForm(product: Product | null) {
    setEditing(product);
    setForm(product ? toForm(product) : EMPTY_FORM);
  }

  function toggleOrdering(key: OrderingKey) {
    setOrdering((current) => (current === key ? `-${key}` : key));
  }

  function sortHeader(key: OrderingKey, label: string) {
    const arrow = ordering === key ? ' ▲' : ordering === `-${key}` ? ' ▼' : '';
    return (
      <th>
        <button type="button" className="link link-hover font-bold" onClick={() => toggleOrdering(key)}>
          {label}
          {arrow}
        </button>
      </th>
    );
  }

  function setVariantRow(index: number, patch: Partial<VariantRow>) {
    setForm((f) => ({ ...f, variants: f.variants.map((row, i) => (i === index ? { ...row, ...patch } : row)) }));
  }

  /** Run a mutation, toast success, reload the list. Returns true on success. */
  async function run(action: () => Promise<unknown>, success: string) {
    setBusy(true);
    try {
      await action();
      pushSuccess(success);
      await reload();
      return true;
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
      return false;
    } finally {
      setBusy(false);
    }
  }

  function validate(): string | null {
    const rows = form.variants;
    if (!form.name.trim() || rows.length === 0 || rows.some((r) => !r.name.trim())) return t.messages.fieldRequired;
    if (rows.some((r) => !isPositiveAmount(r.price.trim()))) return t.messages.invalidPrice;
    if (!rows.some((r) => r.is_active)) return t.messages.fieldRequired;
    const names = rows.map((r) => r.name.trim().toLowerCase());
    if (new Set(names).size !== names.length) return t.messages.fieldRequired;
    return null;
  }

  async function handleSubmit(event: React.FormEvent) {
    event.preventDefault();
    const problem = validate();
    if (problem) {
      pushError(problem);
      return;
    }
    const name = form.name.trim();
    const category = form.category.trim();
    const rows = form.variants.map((row) => ({ ...row, name: row.name.trim(), price: row.price.trim() }));
    const price = rows.find((row) => row.is_active)?.price ?? rows[0].price;

    const saveRows = async (productId: number) => {
      for (let i = 0; i < rows.length; i += 1) {
        const { id, ...fields } = rows[i];
        if (id !== undefined) {
          await api.updateVariant(id, { ...fields, sort_order: i });
        } else {
          const created = await api.createVariant({ product: productId, ...fields, sort_order: i });
          rows[i].id = created.id;
          setVariantRow(i, { id: created.id });
        }
      }
    };

    const ok = await run(async () => {
      if (editing) {
        await api.updateProduct(editing.id, { name, category, price, is_active: form.is_active });
        await saveRows(editing.id);
        const kept = new Set(rows.map((r) => r.id));
        for (const v of editing.variants ?? []) if (!kept.has(v.id)) await api.deleteVariant(v.id);
      } else {
        const product = await api.createProduct({ name, category, price, is_active: form.is_active });
        // Backend auto-creates a "Standard" variant — replace it with the edited rows.
        const auto = await api.allVariants({ product: product.id });
        // From here a failed Save retries as an edit of this product, not a second create.
        setEditing({ ...product, variants: auto });
        await saveRows(product.id);
        for (const v of auto) await api.deleteVariant(v.id);
      }
    }, t.messages.productSaved);
    if (ok) setEditing(undefined);
  }

  async function handleDelete() {
    if (!deleting) return;
    const target = deleting;
    setBusy(true);
    try {
      await api.deleteProduct(target.id);
      pushSuccess(t.messages.changesSaved);
      await reload();
    } catch (err) {
      const message = apiErrorMessage(err, t.messages.deleteBlocked);
      if (/past sales|deactivate/i.test(message)) {
        setBlocked(target);
        pushWarning(t.messages.deleteBlocked);
      } else {
        pushError(message);
      }
    } finally {
      setDeleting(null);
      setBusy(false);
    }
  }

  async function blockedAction(action: () => Promise<unknown>, success: string) {
    if (await run(action, success)) setBlocked(null);
  }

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
        <select className="select select-sm w-auto" value={categoryFilter} onChange={(e) => setCategoryFilter(e.target.value)} aria-label={t.forms.category}>
          <option value="">{t.products.allCategories}</option>
          {categoryOptions.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        <select
          className="select select-sm w-auto"
          value={statusFilter}
          onChange={(e) => setStatusFilter(e.target.value as StatusFilter)}
          aria-label={t.tables.status}
        >
          <option value="active">{t.products.showActiveOnly}</option>
          <option value="all">{t.products.showInactive}</option>
          <option value="inactive">{t.products.inactiveOnly}</option>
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
        empty={products.length === 0}
        emptyText={hasFilter ? t.common.noResults : t.products.empty}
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
              {products.map((product) => (
                <tr key={product.id}>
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
                  <td className="whitespace-nowrap text-xs opacity-70">{formatDate(product.created_at, lang)}</td>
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
                          onClick={() =>
                            void run(
                              () => api.updateProduct(product.id, { is_active: !product.is_active }),
                              product.is_active ? t.messages.productDeactivated : t.messages.productActivated,
                            )
                          }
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
          <form onSubmit={handleSubmit} className="mt-2 flex flex-col gap-2">
            <Field label={t.forms.name}>
              <input type="text" className="input w-full" value={form.name} onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))} maxLength={255} required />
            </Field>
            <Field label={t.forms.category}>
              <input type="text" className="input w-full" value={form.category} onChange={(e) => setForm((f) => ({ ...f, category: e.target.value }))} maxLength={100} />
            </Field>
            <Field
              label={
                <span className="flex w-full items-center justify-between">
                  {t.products.variants}
                  <button type="button" className="btn btn-ghost btn-xs" onClick={() => setForm((f) => ({ ...f, variants: [...f.variants, EMPTY_ROW] }))}>
                    + {t.products.addVariant}
                  </button>
                </span>
              }
            >
              <ul className="list rounded-box border border-base-300 bg-base-100">
                {form.variants.map((row, index) => (
                  <li key={row.id ?? `new-${index}`} className="list-row items-center">
                    <input
                      type="text"
                      className="input input-sm"
                      value={row.name}
                      onChange={(e) => setVariantRow(index, { name: e.target.value })}
                      placeholder={t.forms.variant}
                      maxLength={100}
                      required
                      aria-label={t.forms.variant}
                    />
                    <input
                      type="text"
                      inputMode="decimal"
                      className="input input-sm w-24"
                      value={row.price}
                      onChange={(e) => setVariantRow(index, { price: e.target.value })}
                      placeholder={t.forms.price}
                      required
                      aria-label={t.forms.price}
                    />
                    <input
                      type="checkbox"
                      className="toggle toggle-sm"
                      checked={row.is_active}
                      onChange={(e) => setVariantRow(index, { is_active: e.target.checked })}
                      aria-label={t.forms.active}
                      title={t.forms.active}
                    />
                    <button
                      type="button"
                      className="btn btn-square btn-ghost btn-xs text-error"
                      disabled={form.variants.length <= 1}
                      onClick={() => setForm((f) => ({ ...f, variants: f.variants.filter((_, i) => i !== index) }))}
                      aria-label={`${t.common.delete} ${row.name || index + 1}`}
                    >
                      <X aria-hidden="true" className="size-4" />
                    </button>
                  </li>
                ))}
              </ul>
            </Field>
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
              <Button
                className="btn-ghost hover:text-error"
                disabled={busy}
                onClick={() => void blockedAction(() => api.deleteProduct(blocked.id, true), t.messages.forceDeleted)}
              >
                {t.actions.forceDelete}
              </Button>
              <Button
                className="btn-warning"
                loading={busy}
                onClick={() => void blockedAction(() => api.updateProduct(blocked.id, { is_active: false }), t.messages.productDeactivated)}
              >
                {t.actions.deactivateProduct}
              </Button>
            </>
          }
        >
          <div role="alert" className="alert alert-warning alert-soft my-4 text-sm">
            {t.messages.deleteBlocked}
          </div>
          <p className="opacity-70">{t.products.forceDeleteConfirm}</p>
        </Modal>
      )}
    </div>
  );
}
