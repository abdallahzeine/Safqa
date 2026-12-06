import { useState, type FormEvent } from 'react';
import type { CommandInput, LedgerEntry } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { formatMoney } from '../utils/format';
import { formatWire, parseMoney, wireToCents } from '../utils/money';
import CustomerPicker from './CustomerPicker';
import type { CustomerAccount } from '../utils/customerNames';
import { Button, ErrorAlert, Field, Modal } from './ui';

type DebtEntry = Extract<LedgerEntry, { kind: 'debt' }>;
type DebtChanges = Omit<CommandInput<'debt_update'>, 'id'> & { customer_id?: number };

export type DebtEditAction =
  | { kind: 'add'; customer: string; customerId?: number }
  | { kind: 'edit' | 'delete'; customer: string; entry: DebtEntry };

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
  const { t, lang, currency } = useLanguage();
  const debt = action.kind === 'edit' ? action.entry : null;
  const [name, setName] = useState(action.customer);
  const [customerId, setCustomerId] = useState(action.kind === 'add' ? action.customerId : undefined);
  const [created, setCreated] = useState<CustomerAccount | null>(null);
  const [amount, setAmount] = useState(debt?.amount ?? '');
  const [notes, setNotes] = useState(debt?.notes ?? '');
  const saleLinked = debt !== null && debt.sale_id !== null;
  const nameOk = action.kind !== 'add' || customerId !== undefined;
  const cents = parseMoney(amount);
  const amountOk = saleLinked || (cents !== null && cents > 0);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canWrite || !nameOk || !amountOk) return;
    const changes: DebtChanges = {};
    if (!debt && customerId !== undefined) changes.customer_id = customerId;
    if (debt && notes !== debt.notes) changes.notes = notes.trim();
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
          <bdi>{action.customer}</bdi> · <bdi>{formatMoney(action.entry.remaining_balance, lang, currency)}</bdi>
        </p>
        {error && <ErrorAlert message={error} />}
      </Modal>
    );
  }

  return (
    <Modal title={debt ? t.debts.editDebt : t.debts.addDebt} onClose={onClose} className="max-w-sm">
      <form noValidate onSubmit={submit}>
        {action.kind === 'add' && (
          <CustomerPicker accounts={created ? [...customers, created] : customers} query={name} selected={customerId}
            disabled={busy} onSearch={value => { setName(value); setCustomerId(undefined); }} onSelect={account => {
              setName(account.name);
              setCustomerId(account.id);
              if (!customers.some(row => row.id === account.id)) setCreated(account);
            }} />
        )}
        <Field label={t.forms.amount} hint={saleLinked ? t.debts.saleLinkedAmount
          : amount.trim() !== '' && !amountOk && <span className="text-error">{t.debts.invalidAmount}</span>}
        >
          <input type="text" inputMode="decimal" className="input w-full" aria-label={t.forms.amount}
            value={amount} disabled={busy || saleLinked} onChange={(event) => setAmount(event.target.value)}
          />
        </Field>
        {debt && (
          <Field label={t.debts.notes}>
            <textarea className="textarea w-full" aria-label={t.debts.notes} value={notes} disabled={busy}
              onChange={(event) => setNotes(event.target.value)}
            />
          </Field>
        )}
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
