import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, apiErrorCode, errorMessage } from '../api/client';
import { idSchema, type CommandInput, type CommandOutput, type CustomerLedger, type DocumentRequest } from '../api/contracts';
import { runWithRecovery } from '../api/runWithRecovery';
import { useAuth } from '../auth/AuthContext';
import AccountEditor, { type AccountAction } from '../components/AccountEditor';
import { accountLabel, matchingAccounts } from '../utils/customerNames';
import { Banner } from '../components/Banner';
import CustomerDebtPanel from '../components/CustomerDebtPanel';
import DebtEditor, { type DebtEditAction } from '../components/DebtEditor';
import DebtPaymentForm, { type DebtPayMethod } from '../components/DebtPaymentForm';
import { DocumentPreview } from '../components/DocView';
import { usePending } from '../components/PendingBanner';
import PrintWarning from '../components/PrintWarning';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Button, Field, PageHeader, Panel, Stat, Stats } from '../components/ui';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { localOffsetMinutes } from '../utils/dates';
import { formatCents, formatMoney } from '../utils/format';
import { formatWire, sumCents, wireToCents } from '../utils/money';

type PendingWrite =
  | { command: 'debt_create'; input: CommandInput<'debt_create'> }
  | { command: 'debt_payment_create'; input: CommandInput<'debt_payment_create'> };
export default function DebtsPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, lang, currency } = useLanguage();
  const { isAdmin, recorder } = useAuth();
  const { ready, waiting, check } = usePending();
  const printing = useDocumentPrint();
  const offsetMinutes = localOffsetMinutes();
  const emptyMessage = useEmptyText();
  const list = useLoad(api.customers, []);
  const [search, setSearch] = useState('');
  const [customer, setCustomer] = useState<CommandOutput<'customers_list'>[number]['id'] | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [paying, setPaying] = useState(false);
  const [accountAction, setAccountAction] = useState<AccountAction | null>(null);
  const [destinationDebts, setDestinationDebts] = useState<CommandOutput<'debts_list'>>([]);
  const [editor, setEditor] = useState<DebtEditAction | null>(null);
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [pendingWrite, setPendingWrite] = useState<PendingWrite | null>(null);
  const [cashMissed, setCashMissed] = useState(false);
  const [paymentNotice, setPaymentNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [showStatement, setShowStatement] = useState(false);
  const inFlight = useRef(false);
  const hadPendingDebt = useRef(false);
  const { reload: reloadList } = list;

  const fetchLedger = useCallback(async () => {
    if (customer === null) return null;
    const [history, sales] = await Promise.all([
      api.getCustomerHistory(customer),
      api.allSales(),
    ]);
    return { customer, history, saleItems: new Map(sales.map((sale) => [sale.id, sale.items])) };
  }, [customer]);
  const ledger = useLoad(fetchLedger, null);
  const { reload: reloadLedger } = ledger;
  const customerData = ledger.data?.customer === customer ? ledger.data : null;
  const statement = useMemo((): DocumentRequest | null => (
    showStatement && customerData
      ? { kind: 'statement', customer_id: customerData.customer, utc_offset_minutes: offsetMinutes }
      : null
  ), [showStatement, customerData, offsetMinutes]);
  const query = search.trim().toLowerCase();
  const customers = matchingAccounts(query, list.data);
  const account = list.data.find(row => row.id === customer);
  const totalOwed = useMemo(() => sumCents(list.data.map((row) => wireToCents(row.balance))), [list.data]);
  const pendingDebt = waiting.some(({ operation }) =>
    operation.command === 'debt_create' || operation.command === 'debt_payment_create'
      || operation.command === 'customer_merge' || operation.command === 'debt_payment_move' || operation.command === 'debt_payment_reverse',
  );
  const canWrite = recorder !== null && ready && !pendingDebt && pendingWrite === null && !busy;

  const openCustomer = useCallback((id: number) => {
    setPaying(false);
    setShowStatement(false);
    setCustomer(idSchema.parse(id));
    setPanelOpen(true);
  }, []);

  function closeCustomer() {
    setPanelOpen(false);
    setPaying(false);
    setShowStatement(false);
  }

  const refresh = useCallback(async (openId?: number) => {
    if (openId !== undefined) openCustomer(openId);
    await Promise.all([
      reloadList(),
      openId === undefined || openId === customer ? reloadLedger() : undefined,
    ]);
  }, [customer, openCustomer, reloadLedger, reloadList]);

  useEffect(() => {
    const wasPending = hadPendingDebt.current;
    hadPendingDebt.current = pendingDebt;
    if (pendingDebt || busy) return;
    if (!pendingWrite) {
      if (wasPending) void refresh();
      return;
    }
    let active = true;
    void api.operationLookup(pendingWrite.command, pendingWrite.input).catch(() => null).then((reply) => {
      if (!active) return;
      setPendingWrite(null);
      if (reply?.state === 'committed' && reply.command === pendingWrite.command) {
        if (reply.command === 'debt_payment_create' && reply.result.payment.cash_attached === false) {
          setCashMissed(true);
        }
        if (reply.command === 'debt_create') setSearch('');
        void refresh(reply.result.debt.customer_id);
      } else {
        void refresh();
      }
    });
    return () => { active = false; };
  }, [busy, pendingDebt, pendingWrite, refresh]);

  async function run(action: () => Promise<void>, onError: (err: unknown) => void | Promise<void>) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setActionError(null);
    try {
      await action();
    } catch (err) {
      await onError(err);
    } finally {
      setChecking(false);
      setBusy(false);
      inFlight.current = false;
    }
  }

  async function waitForPending(operation: PendingWrite) {
    setPendingWrite(operation);
    setEditor(null);
    closeCustomer();
    await check();
    await refresh();
  }

  async function handlePayment(ledger: CustomerLedger, amount: number, method: DebtPayMethod) {
    if (!canWrite || !recorder || inFlight.current) return null;
    let remaining = amount;
    let fieldError: string | null = null;
    setPaymentNotice(null);
    await run(async () => {
      // The ledger is oldest first. Each write can be replayed by its own reference.
      for (const entry of ledger.entries) {
        if (entry.kind !== 'debt' || entry.status !== 'open') continue;
        const portion = Math.min(remaining, wireToCents(entry.remaining_balance));
        if (portion <= 0) continue;
        const input = {
          client_reference: crypto.randomUUID(),
          debt: entry.id,
          amount: formatWire(portion),
          method,
        };
        const outcome = await runWithRecovery(recorder, 'debt_payment_create', input, () => setChecking(true));
        if (outcome.state === 'pending' || outcome.state === 'conflict') {
          if (remaining > portion) {
            setPaymentNotice(t.debts.paymentInterrupted.replace('{amount}', formatCents(remaining - portion, lang, currency)));
          }
          await waitForPending({ command: 'debt_payment_create', input });
          return;
        }
        setChecking(false);
        if (method === 'cash') {
          if (outcome.state === 'saved') {
            if (outcome.result.payment.cash_attached === false) setCashMissed(true);
          } else {
            const reply = await api.operationLookup('debt_payment_create', input).catch(() => null);
            if (reply?.state === 'committed' && reply.command === 'debt_payment_create' && reply.result.payment.cash_attached === false) {
              setCashMissed(true);
            }
          }
        }
        remaining -= portion;
        if (remaining === 0) break;
      }
      setPaying(false);
      await refresh();
    }, async (err) => {
      if (remaining < amount) {
        setPaying(false);
        setPaymentNotice(t.debts.partialPayment.replace('{amount}', formatCents(amount - remaining, lang, currency)));
      }
      const code = apiErrorCode(err);
      if (remaining === amount && code === 'overpayment') fieldError = t.messages.amountExceeds;
      else if (remaining === amount && code === 'register_required') fieldError = errorMessage(err, t);
      else setActionError(errorMessage(err, t));
      await refresh();
    });
    return fieldError;
  }

  function saveDebt({ customer_id, ...changes }: Omit<CommandInput<'debt_update'>, 'id'> & { customer_id?: number }) {
    if (!isAdmin || !canWrite || !editor || !recorder) return;
    const action = editor;
    void run(async () => {
      if (action.kind === 'edit') {
        await api.updateDebt(action.entry.id, changes);
      } else if (action.kind === 'delete') {
        await api.deleteDebt(action.entry.id);
      } else {
        const { original_amount } = changes;
        if (customer_id === undefined || original_amount === undefined) return;
        const input = {
          client_reference: crypto.randomUUID(),
          customer_id,
          original_amount,
        };
        const outcome = await runWithRecovery(recorder, 'debt_create', input, () => setChecking(true));
        if (outcome.state === 'pending' || outcome.state === 'conflict') {
          await waitForPending({ command: 'debt_create', input });
          return;
        }
        setEditor(null);
        setSearch('');
        await refresh(customer_id);
        return;
      }
      setEditor(null);
      await refresh();
    }, (err) => {
      setActionError(apiErrorCode(err) === 'protected_history' ? t.debts.deleteBlocked : errorMessage(err, t));
    });
  }

  function openEditor(action: DebtEditAction) {
    setActionError(null);
    setPaying(false);
    setEditor(action);
  }

  function openAccountAction(action: AccountAction) {
    setActionError(null);
    setPaying(false);
    if (action.kind !== 'move') {
      setAccountAction(action);
      return;
    }
    void run(async () => {
      setDestinationDebts(await api.allDebts({ status: 'open' }));
      setAccountAction(action);
    }, err => setActionError(errorMessage(err, t)));
  }

  function saveAccount(input: CommandInput<'customer_update'>) {
    void run(async () => {
      await api.updateCustomer(input);
      setAccountAction(null);
      await refresh();
    }, err => setActionError(errorMessage(err, t)));
  }

  function correctAccount({ target, reason }: { target: number; reason: string }) {
    if (!recorder || !accountAction || accountAction.kind === 'edit') return;
    const action = accountAction;
    const input = { reason, client_reference: crypto.randomUUID() };
    void run(async () => {
      const outcome = action.kind === 'merge'
        ? await runWithRecovery(recorder, 'customer_merge', { ...input, target, source: action.account.id })
        : action.kind === 'move'
          ? await runWithRecovery(recorder, 'debt_payment_move', { ...input, id: action.payment, debt: target })
          : action.kind === 'reverse'
            ? await runWithRecovery(recorder, 'debt_payment_reverse', { ...input, id: action.payment })
            : null;
      if (!outcome) return;
      setAccountAction(null);
      if (outcome.state === 'pending' || outcome.state === 'conflict') await check();
      await refresh(action.kind === 'merge' && outcome.state !== 'conflict' && outcome.state !== 'pending' ? target : undefined);
    }, err => setActionError(errorMessage(err, t)));
  }

  const notices = (
    <>
      <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />
      {cashMissed && <Banner kind="warning" onClose={() => setCashMissed(false)}>{t.messages.debtCashMissed}</Banner>}
      {paymentNotice && <Banner kind="warning" onClose={() => setPaymentNotice(null)}>{paymentNotice}</Banner>}
      {actionError && <Banner kind="error" onClose={() => setActionError(null)}>{actionError}</Banner>}
    </>
  );

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={t.debts.title}
        actions={isAdmin && (
          <Button className="btn-primary btn-sm" disabled={!canWrite || list.loading || list.error !== null}
            onClick={() => openEditor({ kind: 'add', customer: '' })}
          >
            {t.debts.addDebt}
          </Button>
        )}
      />
      {!editor && (printing.failure || cashMissed || paymentNotice || actionError) && (
        <div className={panelOpen ? 'hidden flex-col gap-2 min-[1100px]:flex' : 'flex flex-col gap-2'}>
          {notices}
        </div>
      )}
      <Stats>
        <Stat title={t.debts.totalOwed} value={formatCents(totalOwed, lang, currency)} />
      </Stats>
      <div className={panelOpen ? 'grid items-start gap-6 min-[1100px]:grid-cols-[minmax(0,1fr)_minmax(0,1.5fr)]' : ''}>
        <Panel className="min-w-0">
          <Field label={t.common.search}>
            <input type="search" className="input w-full" aria-label={t.common.search}
              placeholder={t.accounts.search} value={search} onChange={(e) => setSearch(e.target.value)}
            />
          </Field>
          <Async loading={list.loading && list.data.length === 0} error={list.error} onRetry={() => void reloadList()}
            empty={customers.length === 0} emptyText={emptyMessage('debts', list.data.length > 0 && query !== '')}
          >
            <ul className="list gap-1">
              {customers.map((row) => {
                const selected = panelOpen && customer === row.id;
                return (
                  <li key={row.id}>
                    <button type="button" aria-pressed={selected} disabled={busy}
                      onClick={() => openCustomer(row.id)}
                      className={`btn h-auto min-h-11 w-full justify-between gap-3 py-2 text-start ${selected ? 'btn-primary' : 'btn-ghost'}`}
                    >
                      <bdi className="min-w-0 break-words">{accountLabel(row)}</bdi>
                      <bdi className="shrink-0 tabular-nums">{formatMoney(row.balance, lang, currency)}</bdi>
                    </button>
                  </li>
                );
              })}
            </ul>
          </Async>
        </Panel>
        {panelOpen && customer !== null && (
          <CustomerDebtPanel
            key={customer}
            customer={account ? accountLabel(account) : customerData?.history.customer_name ?? ''}
            accountActions={isAdmin && account && (
              <div className="flex flex-wrap gap-2">
                <Button className="btn-sm" disabled={!canWrite} onClick={() => openAccountAction({ kind: 'edit', account })}>{t.accounts.edit}</Button>
                <Button className="btn-sm" disabled={!canWrite || list.data.length < 2} onClick={() => openAccountAction({ kind: 'merge', account })}>{t.accounts.merge}</Button>
              </div>
            )}
            onCorrect={isAdmin ? (kind, payment, debt) => openAccountAction({ kind, payment, debt }) : undefined}
            history={customerData?.history}
            saleItems={customerData?.saleItems}
            loading={ledger.loading || (!customerData && !ledger.error)}
            error={ledger.error}
            busy={busy}
            canWrite={canWrite && !ledger.loading && !ledger.error}
            onClose={closeCustomer}
            onReload={() => void reloadLedger()}
            onReceive={() => { setActionError(null); setPaying(true); }}
            onStatement={() => setShowStatement((shown) => !shown)}
            statement={statement && (
              <div className="flex flex-col items-start gap-2">
                <DocumentPreview input={statement} />
                <Button className="btn-sm" loading={printing.isPrinting(statement)} disabled={busy || ledger.loading}
                  onClick={() => void printing.print(statement)}>
                  {t.common.print}
                </Button>
              </div>
            )}
            onEdit={isAdmin ? openEditor : undefined}
            editing={editor !== null || accountAction !== null}
            notices={notices}
            payment={paying && customerData && (
              <DebtPaymentForm
                balance={customerData.history.total_remaining}
                busy={busy}
                checking={checking}
                canWrite={canWrite && !ledger.loading && !ledger.error}
                onSubmit={(amount, method) => handlePayment(customerData.history, amount, method)}
                onClose={() => setPaying(false)}
              />
            )}
          />
        )}
      </div>
      {isAdmin && accountAction && (
        <AccountEditor action={accountAction} accounts={list.data} debts={destinationDebts}
          busy={busy} error={actionError} onUpdate={saveAccount} onCorrect={correctAccount}
          onClose={() => { setAccountAction(null); setActionError(null); }} />
      )}
      {isAdmin && editor && (
        <DebtEditor action={editor} customers={list.data} canWrite={canWrite} busy={busy} checking={checking} error={actionError}
          onSubmit={saveDebt} onClose={() => { setEditor(null); setActionError(null); }}
        />
      )}
    </div>
  );
}
