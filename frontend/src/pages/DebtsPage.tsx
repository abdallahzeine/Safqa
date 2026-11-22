import { useCallback, useMemo, useState } from 'react';
import { api, apiErrorMessage, type CustomerHistory, type Debt } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useToast } from '../components/Toast';
import { Async, Badge, Button, Choice, EmptyBox, Field, Modal, PageHeader, Panel, Row, Stat, Stats, TableBox } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { formatDateTime, formatMoney } from '../utils/format';
import { printAfterPaint } from '../utils/print';
import { EPS, isCashMissed, isPositiveAmount, sumAmounts, toMoneyString } from '../utils/saleMath';
import { isCancelledStatus } from '../utils/status';

type PayMethod = 'cash' | 'card' | 'other';

export default function DebtsPage() {
  const { t, lang, currency } = useLanguage();
  const { isAdmin } = useAuth();
  const { pushError, pushWarning, pushSuccess } = useToast();
  const money = (v: string | number) => formatMoney(v, lang, currency);

  const [search, setSearch] = useState('');
  const debouncedSearch = useDebounced(search.trim());
  const [statusFilter, setStatusFilter] = useState('all');

  const fetchDebts = useCallback(async () => {
    const [debts, outstanding, openPage] = await Promise.all([
      api.allDebts({
        search: debouncedSearch || undefined,
        status: statusFilter === 'all' ? undefined : statusFilter,
        ordering: '-created_at',
      }),
      api.getOutstanding(),
      // Total open count from backend (full queryset), not current page length.
      api.listDebts({ status: 'open' }),
    ]);
    return { debts, outstanding, openCount: openPage.count };
  }, [debouncedSearch, statusFilter]);
  const { data, loading, error, reload } = useLoad(fetchDebts, { debts: [], outstanding: [], openCount: 0 });
  const { debts, outstanding, openCount } = data;
  const totalOwed = useMemo(() => sumAmounts(outstanding.map((o) => Number.parseFloat(o.total_outstanding))), [outstanding]);

  // Detail + payment
  const [selected, setSelected] = useState<Debt | null>(null);
  const [payAmount, setPayAmount] = useState('');
  const [payMethod, setPayMethod] = useState<PayMethod>('cash');
  // Add/Edit (editing === undefined → closed, null → new debt)
  const [editing, setEditing] = useState<Debt | null | undefined>(undefined);
  const [form, setForm] = useState({ customer: '', amount: '', notes: '' });
  const [deleteTarget, setDeleteTarget] = useState<Debt | null>(null);
  const [busy, setBusy] = useState(false);

  // Ledger + statement
  const [ledgerCustomer, setLedgerCustomer] = useState('');
  const fetchLedger = useCallback(
    () => (ledgerCustomer ? api.getCustomerHistory(ledgerCustomer) : Promise.resolve(null)),
    [ledgerCustomer],
  );
  const ledger = useLoad<CustomerHistory | null>(fetchLedger, null);
  const [statement, setStatement] = useState<string | null>(null);

  const debtStatus = (status: string) =>
    isCancelledStatus(status) ? t.status.cancelled : status === 'open' ? t.status.open : t.status.settled;

  /** Run a mutation, refresh, toast failures. Returns true on success. */
  async function run(action: () => Promise<void>, fallback = t.messages.saveFailed) {
    setBusy(true);
    try {
      await action();
      await reload();
      return true;
    } catch (err) {
      pushError(apiErrorMessage(err, fallback));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function handlePay() {
    if (!selected) return;
    const trimmed = payAmount.trim();
    if (!isPositiveAmount(trimmed)) {
      pushError(t.messages.invalidPrice);
      return;
    }
    if (Number.parseFloat(trimmed) > Number.parseFloat(selected.remaining_balance) + EPS) {
      pushError(t.messages.amountExceeds);
      return;
    }
    await run(async () => {
      const payment = await api.createDebtPayment(selected.id, toMoneyString(Number.parseFloat(trimmed)), payMethod);
      setPayAmount('');
      if (isCashMissed(payment.cash_attached)) pushWarning(`${t.messages.paymentRecorded} — ${t.messages.cashMissed}`);
      else pushSuccess(t.messages.paymentRecorded);
      // Keep stale detail on refresh failure — never close detail after pay.
      setSelected(await api.getDebt(selected.id).catch(() => selected));
    });
  }

  function openForm(debt: Debt | null) {
    setEditing(debt);
    setForm({ customer: debt?.customer_name ?? '', amount: debt?.original_amount ?? '', notes: debt?.notes ?? '' });
  }

  const saleLinked = editing?.sale != null;

  async function handleFormSave() {
    const customer_name = form.customer.trim();
    if (!customer_name) {
      pushError(t.messages.fieldRequired);
      return;
    }
    if (!saleLinked && !isPositiveAmount(form.amount.trim())) {
      pushError(t.messages.invalidPrice);
      return;
    }
    // Sale-linked amount is read-only (derived from sale) — never send it.
    const payload = saleLinked
      ? { customer_name, notes: form.notes }
      : { customer_name, notes: form.notes, original_amount: toMoneyString(Number.parseFloat(form.amount.trim())) };
    const ok = await run(async () => {
      if (editing) await api.updateDebt(editing.id, payload);
      else await api.createDebt(payload as Parameters<typeof api.createDebt>[0]);
    });
    if (ok) {
      setEditing(undefined);
      pushSuccess(t.messages.changesSaved);
    }
  }

  async function handleDelete() {
    if (!deleteTarget) return;
    const target = deleteTarget;
    const ok = await run(() => api.deleteDebt(target.id), t.debts.deleteBlocked);
    if (ok) {
      setDeleteTarget(null);
      setSelected((s) => (s?.id === target.id ? null : s));
      pushSuccess(t.messages.changesSaved);
    }
  }

  function openLedger(customer: string) {
    const name = customer.trim();
    if (!name) return;
    setStatement(null);
    if (name === ledgerCustomer) void ledger.reload();
    else setLedgerCustomer(name);
  }

  async function handleStatement() {
    if (!ledgerCustomer) return;
    setBusy(true);
    try {
      setStatement((await api.getDebtStatement(ledgerCustomer)).receipt);
      printAfterPaint();
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={t.debts.title}
        desc={t.pageDescription.debts}
        actions={
          <button type="button" className="btn btn-primary btn-sm" onClick={() => openForm(null)}>
            {t.debts.addDebt}
          </button>
        }
      />

      <Stats>
        <Stat title={t.debts.totalOwed} value={money(totalOwed)} tone="text-error" />
        <Stat title={t.debts.outstanding} value={outstanding.length} />
        <Stat title={t.tables.balance} value={t.debts.openCount.replace('{count}', `${openCount}`)} />
      </Stats>

      {outstanding.length > 0 && (
        <Panel title={t.debts.outstanding}>
          <div className="flex flex-wrap gap-2">
            {outstanding.map((o) => {
              const name = o.customer_name.trim();
              return (
                <button
                  key={name}
                  type="button"
                  onClick={() => openLedger(name)}
                  className={`btn btn-sm ${ledgerCustomer === name ? 'btn-primary' : 'btn-outline'}`}
                >
                  {name} · {money(o.total_outstanding)}
                  <span className="badge badge-sm">{o.count}</span>
                </button>
              );
            })}
          </div>
        </Panel>
      )}

      <Panel>
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <Field label={t.common.search} className="sm:col-span-2">
            <input type="search" className="input input-sm w-full" placeholder={t.debts.searchPlaceholder} value={search} onChange={(e) => setSearch(e.target.value)} />
          </Field>
          <Field label={t.tables.status}>
            <select className="select select-sm w-full" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)}>
              <option value="all">{t.historyPage.allStatuses}</option>
              <option value="open">{t.status.open}</option>
              <option value="paid">{t.status.settled}</option>
              <option value="cancelled">{t.status.cancelled}</option>
            </select>
          </Field>
        </div>
      </Panel>

      <Async loading={loading} error={error} onRetry={() => void reload()} empty={debts.length === 0} emptyText={t.debts.noDebts} rows={6}>
        <TableBox>
          <table className="table table-zebra">
            <thead>
              <tr>
                <th>{t.tables.customer}</th>
                <th>{t.debts.saleLink}</th>
                <th>{t.tables.original}</th>
                <th>{t.tables.balance}</th>
                <th>{t.tables.status}</th>
                <th className="text-end">{t.tables.actions}</th>
              </tr>
            </thead>
            <tbody>
              {debts.map((debt) => (
                <tr key={debt.id}>
                  <td className="font-medium">{debt.customer_name}</td>
                  <td className="font-mono text-xs">{debt.sale ? `#${debt.sale}` : '—'}</td>
                  <td>{money(debt.original_amount)}</td>
                  <td className="font-bold">{money(debt.remaining_balance)}</td>
                  <td>
                    <Badge code={debt.status}>{debtStatus(debt.status)}</Badge>
                  </td>
                  <td>
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        className="btn btn-xs"
                        onClick={() => {
                          setSelected(debt);
                          setPayAmount('');
                        }}
                      >
                        {t.common.view}
                      </button>
                      {isAdmin && (
                        <>
                          <button type="button" className="btn btn-outline btn-xs" onClick={() => openForm(debt)}>
                            {t.common.edit}
                          </button>
                          <button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setDeleteTarget(debt)}>
                            {t.common.delete}
                          </button>
                        </>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableBox>
      </Async>

      {ledgerCustomer && (
        <Panel
          title={`${t.debts.ledger}: ${ledgerCustomer}`}
          actions={
            ledger.data && (
              <Button className="btn-outline btn-xs" loading={busy} onClick={() => void handleStatement()}>
                {t.debts.statement}
              </Button>
            )
          }
        >
          <Async loading={ledger.loading} error={ledger.error} onRetry={() => void ledger.reload()} rows={3}>
            {ledger.data && (
              <>
                <p className="text-xs opacity-70">
                  {t.debts.totalOwed}: <b>{money(ledger.data.total_remaining)}</b>
                </p>
                <ul className="list rounded-box bg-base-100">
                  {ledger.data.entries.map((e) => (
                    <li key={`${e.kind}-${e.id}`} className="list-row items-center py-2 text-sm">
                      <Badge code={e.kind}>{e.kind === 'debt' ? t.status.debt : t.actions.recordPayment}</Badge>
                      <span className="flex items-center gap-2 text-xs opacity-70">
                        {formatDateTime(e.occurred_at, lang)}
                        {e.kind === 'debt' && e.order_number != null && <span className="font-mono">#{e.order_number}</span>}
                        {e.kind === 'payment' && <Badge code={e.method} className="badge-xs">{e.method}</Badge>}
                      </span>
                      <span className="font-bold">{money(e.amount)}</span>
                    </li>
                  ))}
                </ul>
                {statement && (
                  <pre dir="ltr" className="print-area hidden w-fit font-mono text-xs leading-relaxed whitespace-pre-wrap print:block">
                    {statement}
                  </pre>
                )}
              </>
            )}
          </Async>
        </Panel>
      )}

      {selected && (
        <Modal
          title={
            <>
              <span>{selected.customer_name}</span>
              <Badge code={selected.status} className="">
                {debtStatus(selected.status)}
              </Badge>
            </>
          }
          onClose={() => setSelected(null)}
          className="max-w-lg"
          actions={
            <>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  openLedger(selected.customer_name);
                  setSelected(null);
                }}
              >
                {t.debts.ledger}
              </button>
              <button type="button" className="btn btn-sm" onClick={() => setSelected(null)}>
                {t.common.close}
              </button>
            </>
          }
        >
          <div className="mt-2 flex flex-col gap-1 text-sm">
            <Row label={t.tables.original}>{money(selected.original_amount)}</Row>
            <Row label={t.tables.balance}>{money(selected.remaining_balance)}</Row>
            {selected.sale && (
              <Row label={t.debts.saleLink} className="text-xs">
                <span className="font-mono">#{selected.sale}</span>
              </Row>
            )}
            {(selected.notes ?? '').trim() && <p className="rounded-box bg-base-200 px-3 py-2 text-xs">{selected.notes}</p>}
          </div>

          <div className="divider" />
          <h4 className="mb-2 text-sm font-semibold">{t.payments.title}</h4>
          {selected.payments.length === 0 ? (
            <EmptyBox message={t.payments.noPayments} />
          ) : (
            <ul className="list max-h-48 overflow-y-auto rounded-box bg-base-200">
              {selected.payments.map((p) => (
                <li key={p.id} className="list-row items-center py-2 text-sm">
                  <Badge code={p.method} className="badge-xs">{p.method}</Badge>
                  <span className="text-xs opacity-70">{formatDateTime(p.occurred_at, lang)}</span>
                  <span className="font-bold">{money(p.amount)}</span>
                </li>
              ))}
            </ul>
          )}

          {selected.status === 'open' && (
            <fieldset className="fieldset mt-4 rounded-box border border-base-300 p-4">
              <legend className="fieldset-legend">{t.debts.recordPayment}</legend>
              <Choice
                value={payMethod}
                onChange={setPayMethod}
                options={[
                  { id: 'cash', label: t.status.cash },
                  { id: 'card', label: t.status.card },
                  { id: 'other', label: t.status.other },
                ]}
              />
              <div className="join w-full">
                <input
                  type="number"
                  min="0"
                  step="0.01"
                  aria-label={t.debts.paymentAmount}
                  placeholder={t.debts.paymentAmount}
                  className="input input-sm join-item w-full"
                  value={payAmount}
                  onChange={(e) => setPayAmount(e.target.value)}
                />
                <button
                  type="button"
                  className="btn btn-outline btn-sm join-item"
                  disabled={busy}
                  onClick={() => setPayAmount(toMoneyString(Number.parseFloat(selected.remaining_balance)))}
                >
                  {t.actions.payInFull}
                </button>
                <Button className="btn-primary btn-sm join-item" loading={busy} onClick={() => void handlePay()}>
                  {t.actions.recordPayment}
                </Button>
              </div>
            </fieldset>
          )}
        </Modal>
      )}

      {editing !== undefined && (
        <Modal
          title={editing ? t.debts.editDebt : t.debts.addDebt}
          onClose={() => setEditing(undefined)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setEditing(undefined)}>
                {t.common.cancel}
              </button>
              <Button className="btn-primary btn-sm" loading={busy} onClick={() => void handleFormSave()}>
                {t.common.save}
              </Button>
            </>
          }
        >
          <Field label={t.forms.customer}>
            <input type="text" className="input w-full" value={form.customer} autoFocus onChange={(e) => setForm({ ...form, customer: e.target.value })} />
          </Field>
          <Field label={t.forms.amount} hint={saleLinked && t.debts.saleLinkedAmount}>
            <input
              type="number"
              min="0"
              step="0.01"
              className="input w-full"
              value={form.amount}
              onChange={(e) => setForm({ ...form, amount: e.target.value })}
              disabled={saleLinked}
            />
          </Field>
          <Field label={t.debts.notes}>
            <textarea className="textarea w-full" value={form.notes} onChange={(e) => setForm({ ...form, notes: e.target.value })} />
          </Field>
        </Modal>
      )}

      {deleteTarget && (
        <Modal
          title={t.debts.deleteDebt}
          onClose={() => setDeleteTarget(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setDeleteTarget(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error btn-sm" loading={busy} onClick={() => void handleDelete()}>
                {t.common.delete}
              </Button>
            </>
          }
        >
          <p className="py-3 text-sm opacity-70">{t.debts.deleteConfirm}</p>
          <p className="text-sm font-medium">
            {deleteTarget.customer_name} · {money(deleteTarget.remaining_balance)}
          </p>
        </Modal>
      )}
    </div>
  );
}
