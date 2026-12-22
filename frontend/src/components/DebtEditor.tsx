import { useState, type FormEvent } from 'react';
import type { CommandInput, LedgerEntry } from '../api/contracts';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { formatBox, formatWire, parseMoney, wireToCents } from '../utils/money';
import CustomerPicker from './CustomerPicker';
import type { CustomerAccount } from '../utils/customerNames';
import { Button, ErrorAlert, Field, Modal } from './ui';

type DebtEntry = Extract<LedgerEntry, { kind: 'debt' }>;
type DebtChanges = Omit<CommandInput<'debt_update'>, 'id'> & { customer_id?: number };

export type DebtEditAction =
  | { kind: 'add'; customer: string; customerId?: number }
  | { kind: 'edit'; customer: string; customerId?: number; entry: DebtEntry }
  | { kind: 'delete'; customer: string; entry: DebtEntry };

type DebtEditorProps = {
  action: DebtEditAction;
  customers: CustomerAccount[];
  canWrite: boolean;
  busy: boolean;
  checking: boolean;
  error: string | null;
  onSubmit: (changes: DebtChanges) => void;
  onClose: () => void;
};

export default function DebtEditor({ action, customers, canWrite, busy, checking, error, onSubmit, onClose }: DebtEditorProps) {
  const { t } = useLanguage();
  const { money } = useFormat();
  const debt = action.kind === 'edit' ? action.entry : null;
  const [name, setName] = useState(action.customer);
  // The account the debt is on now, when editing. Only a different account is sent, so a save that
  // leaves the account alone changes nothing about who owes it.
  const currentId = action.kind === 'edit' ? action.customerId : undefined;
  const [customerId, setCustomerId] = useState(action.kind === 'delete' ? undefined : action.customerId);
  const [created, setCreated] = useState<CustomerAccount | null>(null);
  const [amount, setAmount] = useState(debt ? formatBox(wireToCents(debt.amount)) : '');
  const [notes, setNotes] = useState(debt?.notes ?? '');
  const saleLinked = debt !== null && debt.sale_id !== null;
  // A debt needs an account chosen, except an old one that arrived without an account to start from.
  const nameOk = customerId !== undefined || (debt !== null && currentId === undefined);
  const cents = parseMoney(amount);
  const amountOk = saleLinked || (cents !== null && cents > 0);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canWrite || !nameOk || !amountOk) return;
    const changes: DebtChanges = {};
    if (customerId !== undefined && customerId !== currentId) changes.customer_id = customerId;
    // An edit sends the note when it changed. A new debt sends one only when something was typed.
    if (debt ? notes !== debt.notes : notes.trim() !== '') changes.notes = notes.trim();
    if (!saleLinked && cents !== null && (!debt || cents !== wireToCents(debt.amount))) {
      changes.original_amount = formatWire(cents);
    }
    onSubmit(changes);
  }

  if (action.kind === 'delete') {
    return (
      <Modal title={t.debts.deleteDebt} onClose={onClose} className="max-w-sm" actions={
        <>
          <Button className="btn-sm" disabled={busy} onClick={onClose}>{t.common.cancel}</Button>
          <Button className="btn-error btn-sm" disabled={!canWrite} loading={busy} onClick={() => onSubmit({})}>{t.common.delete}</Button>
        </>
      }>
        <p className="py-3 text-sm">{t.debts.deleteConfirm}</p>
        <p className="mb-3 text-sm font-medium">
          <bdi>{action.customer}</bdi> · <bdi>{money(action.entry.remaining_balance)}</bdi>
        </p>
        {error && <ErrorAlert message={error} />}
      </Modal>
    );
  }

  return (
    <Modal title={debt ? t.debts.editDebt : t.debts.addDebt} onClose={onClose} className="max-w-sm">
      <form noValidate onSubmit={submit}>
        <CustomerPicker accounts={created ? [...customers, created] : customers} query={name} selected={customerId}
          disabled={busy} onSearch={value => { setName(value); setCustomerId(undefined); }} onSelect={account => {
            setName(account.name);
            setCustomerId(account.id);
            if (!customers.some(row => row.id === account.id)) setCreated(account);
          }} />
        <Field label={t.forms.amount} hint={saleLinked ? t.debts.saleLinkedAmount
          : amount.trim() !== '' && !amountOk && <span className="text-error">{t.debts.invalidAmount}</span>}
        >
          <input type="text" inputMode="decimal" className="input w-full" aria-label={t.forms.amount}
            value={amount} disabled={busy || saleLinked} onChange={(event) => setAmount(event.target.value)}
          />
        </Field>
        <Field label={t.debts.notes}>
          <textarea className="textarea w-full" aria-label={t.debts.notes} value={notes} disabled={busy}
            onChange={(event) => setNotes(event.target.value)}
          />
        </Field>
        {error && <ErrorAlert message={error} />}
        {checking && <p role="status" className="text-sm">{t.debts.checking}</p>}
        <div className="modal-action">
          <Button className="btn-sm" disabled={busy} onClick={onClose}>{t.common.cancel}</Button>
          <Button type="submit" className="btn-primary btn-sm" loading={busy} disabled={!canWrite || !nameOk || !amountOk}>
            {t.common.save}
          </Button>
        </div>
      </form>
    </Modal>
  );
}
