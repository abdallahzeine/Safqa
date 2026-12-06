import { useState, type FormEvent } from 'react';
import type { CommandInput, CommandOutput, LedgerEntry } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { formatAmount, formatMoney } from '../utils/format';
import { formatWire, parseMoney, wireToCents } from '../utils/money';
import { similarCustomers } from '../utils/customerNames';
import { Button, ErrorAlert, Field, Modal } from './ui';

type DebtEntry = Extract<LedgerEntry, { kind: 'debt' }>;
type CustomerBalance = Pick<CommandOutput<'debts_outstanding'>[number], 'customer_name' | 'total_outstanding'>;

export type DebtEditAction =
  | { kind: 'add'; customer: string }
  | { kind: 'edit' | 'delete'; customer: string; entry: DebtEntry };

type DebtEditorProps = {
  action: DebtEditAction;
  customers: CustomerBalance[];
  canWrite: boolean;
  busy: boolean;
  checking: boolean;
  error: string | null;
  onSubmit: (changes: Omit<CommandInput<'debt_update'>, 'id'>) => void;
  onClose: () => void;
};

export default function DebtEditor({ action, customers, canWrite, busy, checking, error, onSubmit, onClose }: DebtEditorProps) {
  const { t, lang, currency } = useLanguage();
  const debt = action.kind === 'edit' ? action.entry : null;
  const [name, setName] = useState(action.customer);
  const [amount, setAmount] = useState(debt?.amount ?? '');
  const [notes, setNotes] = useState(debt?.notes ?? '');
  const saleLinked = debt !== null && debt.sale_id !== null;
  const nameOk = name.trim() !== '';
  const cents = parseMoney(amount);
  const amountOk = saleLinked || (cents !== null && cents > 0);
  const suggestions = action.kind === 'add' && nameOk
    ? new Set(similarCustomers(name, customers.map((customer) => customer.customer_name)))
    : null;

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canWrite || !nameOk || !amountOk) return;
    const customer_name = name === action.customer ? name : name.trim();
    const changes: Omit<CommandInput<'debt_update'>, 'id'> = {};
    if (!debt || customer_name !== action.customer) changes.customer_name = customer_name;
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
        <Field label={t.forms.customer}>
          <input type="text" className="input w-full" aria-label={t.forms.customer} value={name} autoFocus
            disabled={busy} onChange={(event) => setName(event.target.value)}
          />
          {suggestions && suggestions.size > 0 && (
            <div className="flex h-[44px] flex-wrap content-start gap-1 overflow-y-auto">
              {customers.filter((row) => suggestions.has(row.customer_name)).map(({ customer_name, total_outstanding }) => (
                <Button key={customer_name} className="btn-sm h-auto max-w-full whitespace-normal" disabled={busy} onClick={() => setName(customer_name)}>
                  <span className="break-words">
                    <bdi>{customer_name}</bdi> ({t.checkout.owes.replace('{amount}', formatAmount(total_outstanding, lang))})
                  </span>
                </Button>
              ))}
            </div>
          )}
        </Field>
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
