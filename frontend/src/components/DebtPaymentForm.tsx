import { useId, useState, type FormEvent } from 'react';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { formatBox, MAX_CENTS, parsePaymentAmount, wireToCents } from '../utils/money';
import { Button, Choice, Field } from './ui';

export type DebtPayMethod = 'cash' | 'card';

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
  const { moneyCents } = useFormat();
  const errorId = useId();
  const [amount, setAmount] = useState('');
  // True from "Pay all" filling the most one payment can be, until the amount is changed.
  const [cappedNote, setCappedNote] = useState(false);
  const [method, setMethod] = useState<DebtPayMethod>('cash');
  const [serverError, setServerError] = useState<string | null>(null);
  const cents = parsePaymentAmount(amount);
  const balanceCents = wireToCents(balance);
  // A customer's balance can pass MAX_CENTS, but Rust refuses one payment above it, so the form never sends one.
  const largestPayment = moneyCents(MAX_CENTS);
  const amountError = amount.trim() === '' ? null
    : cents === null || cents === 0 ? t.debts.invalidAmount
      : cents > balanceCents ? t.messages.amountExceeds
        : cents > MAX_CENTS ? t.messages.paymentTooLarge.replace('{amount}', largestPayment) : null;
  const fieldError = serverError ?? amountError;

  function changeAmount(value: string) {
    setAmount(value);
    setCappedNote(false);
    setServerError(null);
  }

  function payInFull() {
    const capped = balanceCents > MAX_CENTS;
    setAmount(formatBox(capped ? MAX_CENTS : balanceCents));
    setCappedNote(capped);
    setServerError(null);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canWrite || busy || amountError || cents === null || cents <= 0 || cents > balanceCents || cents > MAX_CENTS) return;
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
              <Button className="join-item btn-outline" onClick={payInFull}>{t.actions.payInFull}</Button>
            </div>
            {fieldError && <p id={errorId} className="text-xs text-error">{fieldError}</p>}
            {cappedNote && <p role="status" className="text-xs">{t.debts.payInFullCapped.replace('{amount}', largestPayment)}</p>}
          </Field>
          <Choice value={method} itemClass="" onChange={(nextMethod) => {
            setMethod(nextMethod);
            setServerError(null);
          }} options={[
            { id: 'cash', label: t.status.cash },
            { id: 'card', label: t.status.card },
          ]} />
        </fieldset>
        {checking && <p role="status" className="text-sm">{t.debts.checking}</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <Button className="btn-ghost" disabled={busy} onClick={onClose}>{t.common.cancel}</Button>
          <Button type="submit" className="btn-primary" loading={busy} disabled={!canWrite || cents === null || !!amountError}>
            {t.debts.recordPayment}
          </Button>
        </div>
      </div>
    </form>
  );
}
