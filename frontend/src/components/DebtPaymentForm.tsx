import { useId, useState, type FormEvent } from 'react';
import { useLanguage } from '../i18n/useLanguage';
import { wireToCents } from '../utils/money';
import { Button, Choice, Field } from './ui';

export type DebtPayMethod = 'cash' | 'card';

// A customer's total can be larger than the maximum for an individual debt.
function parsePaymentAmount(text: string): number | null {
  const match = /^(\d*)(?:\.(\d{0,2}))?$/.exec(text.trim());
  if (!match) return null;
  const [, whole, fraction = ''] = match;
  if (whole === '' && fraction === '') return null;
  const cents = Number(whole + fraction.padEnd(2, '0'));
  return Number.isSafeInteger(cents) ? cents : null;
}

type DebtPaymentFormProps = {
  balance: string;
  busy: boolean;
  checking: boolean;
  canWrite: boolean;
  onSubmit: (amount: number, method: DebtPayMethod) => Promise<string | null>;
  onClose: () => void;
};

export default function DebtPaymentForm({ balance, busy, checking, canWrite, onSubmit, onClose }: DebtPaymentFormProps) {
  const { t } = useLanguage();
  const errorId = useId();
  const [amount, setAmount] = useState('');
  const [method, setMethod] = useState<DebtPayMethod>('cash');
  const [serverError, setServerError] = useState<string | null>(null);
  const cents = parsePaymentAmount(amount);
  const balanceCents = wireToCents(balance);
  const amountError = amount.trim() === '' ? null
    : cents === null || cents === 0 ? t.debts.invalidAmount
      : cents > balanceCents ? t.messages.amountExceeds : null;
  const fieldError = serverError ?? amountError;

  function changeAmount(value: string) {
    setAmount(value);
    setServerError(null);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canWrite || busy || amountError || cents === null || cents <= 0 || cents > balanceCents) return;
    setServerError(null);
    const error = await onSubmit(cents, method);
    if (error) setServerError(error);
  }

  return (
    <form noValidate className="card card-border card-sm" onSubmit={(event) => void submit(event)}>
      <div className="card-body text-sm">
        <fieldset disabled={!canWrite} className="fieldset flex min-w-0 flex-col gap-2 text-sm">
          <Field label={t.debts.paymentAmount}>
            <div className="join w-full">
              <input type="text" inputMode="decimal" autoFocus aria-label={t.debts.paymentAmount} aria-invalid={!!fieldError}
                aria-describedby={fieldError ? errorId : undefined}
                className={`input join-item w-full min-w-0 ${fieldError ? 'input-error' : ''}`}
                value={amount} onChange={(event) => changeAmount(event.target.value)}
              />
              <Button className="join-item btn-outline" onClick={() => changeAmount(balance)}>{t.actions.payInFull}</Button>
            </div>
            {fieldError && <p id={errorId} className="text-xs text-error">{fieldError}</p>}
          </Field>
          <Choice value={method} onChange={(nextMethod) => {
            setMethod(nextMethod);
            setServerError(null);
          }} options={[
            { id: 'cash', label: t.status.cash },
            { id: 'card', label: t.status.card },
          ]} />
        </fieldset>
        {checking && <p role="status" className="text-sm">{t.debts.checking}</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <Button className="btn-sm btn-ghost" disabled={busy} onClick={onClose}>{t.common.cancel}</Button>
          <Button type="submit" className="btn-primary btn-sm" loading={busy} disabled={!canWrite || cents === null || !!amountError}>
            {t.debts.recordPayment}
          </Button>
        </div>
      </div>
    </form>
  );
}
