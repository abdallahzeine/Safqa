import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, apiErrorCode, errorMessage } from '../api/client';
import { commandSchemas, idSchema, type CommandInput, type CommandOutput, type DocumentRequest } from '../api/contracts';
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
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { customerPaymentInput, type CustomerPaymentInput } from '../utils/customerPayment';
import { formatCents, formatMoney } from '../utils/format';
import { sumCents, wireToCents } from '../utils/money';

type PendingWrite =
  | { command: 'debt_create'; input: CommandInput<'debt_create'> }
  | { command: 'customer_payment_create'; input: CustomerPaymentInput };
/** The payment that was just saved: what it came to, and the receipt the cashier can print for it. */
type SavedPayment = { amount: string; receipt: DocumentRequest };
function savedPaymentOf(reference: string, amount: string): SavedPayment {
  const receipt = commandSchemas.document_image.input.parse({ kind: 'payment_receipt', client_reference: reference });
  return { amount, receipt };
}
export default function DebtsPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, lang, currency } = useLanguage();
  const { isAdmin, recorder } = useAuth();
  const { ready, waiting, check } = usePending();
  const { settings } = useShopSettings();
  const printing = useDocumentPrint();
  const emptyMessage = useEmptyText();
  const list = useLoad(api.customers, []);
  const [search, setSearch] = useState('');
  const [customer, setCustomer] = useState<CommandOutput<'customers_list'>[number]['id'] | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [paying, setPaying] = useState(false);
  const [accountAction, setAccountAction] = useState<AccountAction | null>(null);
  const [editor, setEditor] = useState<DebtEditAction | null>(null);
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [pendingWrite, setPendingWrite] = useState<PendingWrite | null>(null);
  const [cashMissed, setCashMissed] = useState(false);
  const [savedPayment, setSavedPayment] = useState<SavedPayment | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [showStatement, setShowStatement] = useState(false);
  const inFlight = useRef(false);
  const hadPendingDebt = useRef(false);
  const { reload: reloadList } = list;

  const fetchLedger = useCallback(async () => {
    if (customer === null) return null;
    return { customer, history: await api.getCustomerHistory(customer) };
  }, [customer]);
  const ledger = useLoad(fetchLedger, null);
  const { reload: reloadLedger } = ledger;
  const customerData = ledger.data?.customer === customer ? ledger.data : null;
  const statement = useMemo((): DocumentRequest | null => (
    isAdmin && showStatement && customerData
      ? { kind: 'statement', customer_id: customerData.customer }
      : null
  ), [isAdmin, showStatement, customerData]);
  const query = search.trim().toLowerCase();
  const customers = matchingAccounts(query, list.data);
  const account = list.data.find(row => row.id === customer);
  const totalOwed = useMemo(() => sumCents(list.data.map((row) => wireToCents(row.balance))), [list.data]);
  const pendingDebt = waiting.some(({ operation }) =>
    operation.command === 'debt_create' || operation.command === 'debt_payment_create' || operation.command === 'customer_payment_create'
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
        if (reply.command === 'customer_payment_create' && pendingWrite.command === 'customer_payment_create') {
          // Found saved after a lost answer: the receipt can be printed, but it is not printed on its own.
          setSavedPayment(savedPaymentOf(pendingWrite.input.client_reference, reply.result.amount));
          if (reply.result.cash_attached === false) setCashMissed(true);
          void refresh(reply.result.customer_id);
        } else if (reply.command === 'debt_create') {
          setSearch('');
          void refresh(reply.result.debt.customer_id);
        }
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

  // One request for the whole amount. Rust spreads it over the customer's open debts, oldest first, and
  // saves all of it or none of it, so there is no half-applied payment to untangle.
  async function handlePayment(amount: number, method: DebtPayMethod) {
    if (!canWrite || !recorder || customer === null || inFlight.current) return null;
    let fieldError: string | null = null;
    setSavedPayment(null);
    await run(async () => {
      const input = customerPaymentInput(customer, amount, method);
      const outcome = await runWithRecovery(recorder, 'customer_payment_create', input, () => setChecking(true));
      if (outcome.state === 'pending' || outcome.state === 'conflict') {
        await waitForPending({ command: 'customer_payment_create', input });
        return;
      }
      setChecking(false);
      const saved = savedPaymentOf(input.client_reference, outcome.result.amount);
      setSavedPayment(saved);
      if (outcome.result.cash_attached === false) setCashMissed(true);
      // Like a sale: print by itself only for a payment saved just now, not one found saved afterwards.
      if (outcome.state === 'saved' && !outcome.result.duplicate && settings.autoPrint) void printing.print(saved.receipt);
      setPaying(false);
      await refresh();
    }, async (err) => {
      const code = apiErrorCode(err);
      if (code === 'overpayment') fieldError = t.messages.amountExceeds;
      else if (code === 'register_required') fieldError = errorMessage(err, t);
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
        // The editor sends customer_id only when the owner picked another account.
        await api.updateDebt(action.entry.id, customer_id === undefined ? changes : { ...changes, customer_id });
      } else if (action.kind === 'delete') {
        await api.deleteDebt(action.entry.id);
      } else {
        const { original_amount, notes } = changes;
        if (customer_id === undefined || original_amount === undefined) return;
        const input = {
          client_reference: crypto.randomUUID(),
          customer_id,
          original_amount,
          // The editor sends a note only when one was typed.
          ...(notes !== undefined && { notes }),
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
      // A credit-limit refusal names the limit and the balance, written in the shop's currency.
      setActionError(apiErrorCode(err) === 'protected_history'
        ? t.debts.deleteBlocked
        : errorMessage(err, t, wire => formatMoney(wire, lang, currency)));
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
    setAccountAction(action);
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
      {savedPayment && (
        <Banner kind="success" onClose={() => setSavedPayment(null)}>
          <span className="flex flex-wrap items-center gap-2">
            <span>{t.debts.paymentSaved.replace('{amount}', formatMoney(savedPayment.amount, lang, currency))}</span>
            <Button className="btn-sm" loading={printing.isPrinting(savedPayment.receipt)}
              onClick={() => void printing.print(savedPayment.receipt)}>
              {t.debts.printReceipt}
            </Button>
          </span>
        </Banner>
      )}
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
      {!editor && (printing.failure || cashMissed || savedPayment || actionError) && (
        <div className={panelOpen ? 'hidden flex-col gap-2 min-[1100px]:flex' : 'flex flex-col gap-2'}>
          {notices}
        </div>
      )}
      <Stats>
        <Stat title={t.debts.totalOwed} value={formatCents(totalOwed, lang, currency)} />
      </Stats>
      <div className={panelOpen ? 'grid items-start gap-6 min-[1100px]:grid-cols-[minmax(0,1fr)_minmax(0,1.5fr)]' : 'max-w-2xl'}>
        <Panel className="min-w-0">
          <Field label={t.common.search}>
            <input type="search" className="input w-full" aria-label={t.common.search}
              placeholder={t.accounts.search} value={search} onChange={(e) => setSearch(e.target.value)}
            />
          </Field>
          <Async loading={list.loading && list.data.length === 0} error={list.error} onRetry={() => void reloadList()}
            empty={customers.length === 0} emptyText={emptyMessage('debts', list.data.length > 0 && query !== '')}
          >
            <ul className="menu menu-lg w-full gap-1 p-0">
              {customers.map((row) => {
                const selected = panelOpen && customer === row.id;
                return (
                  <li key={row.id}>
                    <button type="button" aria-pressed={selected} disabled={busy}
                      onClick={() => openCustomer(row.id)}
                      className={selected ? 'flex justify-between gap-3 menu-active' : 'flex justify-between gap-3'}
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
              <>
                <Button className="btn-sm" disabled={!canWrite} onClick={() => openAccountAction({ kind: 'edit', account })}>{t.accounts.edit}</Button>
                <Button className="btn-sm" disabled={!canWrite || list.data.length < 2} onClick={() => openAccountAction({ kind: 'merge', account })}>{t.accounts.merge}</Button>
              </>
            )}
            onCorrect={isAdmin ? (kind, payment, debt) => openAccountAction({ kind, payment, debt }) : undefined}
            history={customerData?.history}
            loading={ledger.loading || (!customerData && !ledger.error)}
            error={ledger.error}
            busy={busy}
            canWrite={canWrite && !ledger.loading && !ledger.error}
            onClose={closeCustomer}
            onReload={() => void reloadLedger()}
            onReceive={() => { setActionError(null); setPaying(true); }}
            onPrintReceipt={(receipt) => void printing.print(receipt)}
            isPrinting={printing.isPrinting}
            onStatement={isAdmin ? () => setShowStatement((shown) => !shown) : undefined}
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
                onSubmit={handlePayment}
                onClose={() => setPaying(false)}
              />
            )}
          />
        )}
      </div>
      {isAdmin && accountAction && (
        <AccountEditor action={accountAction} accounts={list.data}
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
