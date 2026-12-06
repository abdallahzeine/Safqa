import { useState, type FormEvent } from 'react';
import type { CommandInput, CommandOutput } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { formatMoney } from '../utils/format';
import { formatWire, parseMoney } from '../utils/money';
import { accountLabel, type CustomerAccount } from '../utils/customerNames';
import { Button, ErrorAlert, Field, Modal } from './ui';

export type AccountAction =
  | { kind: 'edit' | 'merge'; account: CustomerAccount }
  | { kind: 'move' | 'reverse'; payment: number; debt: number };

type Props = {
  action: AccountAction;
  accounts: CustomerAccount[];
  debts: CommandOutput<'debts_list'>;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onUpdate: (input: CommandInput<'customer_update'>) => void;
  onCorrect: (values: { target: number; reason: string }) => void;
};

export default function AccountEditor({ action, accounts, debts, busy, error, onClose, onUpdate, onCorrect }: Props) {
  const { t, lang, currency } = useLanguage();
  const account = 'account' in action ? action.account : null;
  const [name, setName] = useState(account?.name ?? '');
  const [phone, setPhone] = useState(account?.phone ?? '');
  const [note, setNote] = useState(account?.note ?? '');
  const [limit, setLimit] = useState(account?.credit_limit ?? '');
  const [target, setTarget] = useState('');
  const [reason, setReason] = useState('');
  const limitCents = limit.trim() === '' ? null : parseMoney(limit);
  const validLimit = limit.trim() === '' || limitCents !== null;
  const canSave = action.kind === 'edit' ? name.trim() !== '' && validLimit
    : reason.trim() !== '' && (action.kind === 'reverse' || target !== '');
  const options = action.kind === 'merge'
    ? accounts.filter(row => row.id !== action.account.id).map(row => ({ id: row.id, label: accountLabel(row) }))
    : action.kind === 'move'
      ? debts.filter(row => row.id !== action.debt && row.status === 'open').map(row => ({
        id: row.id,
        label: `#${row.id} · ${accountLabel({ name: row.customer_name, phone: row.customer_phone ?? null })} · ${formatMoney(row.remaining_balance, lang, currency)}`,
      }))
      : [];

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!canSave || busy) return;
    if (action.kind === 'edit') {
      onUpdate({ id: action.account.id, name, phone, note, credit_limit: limitCents === null ? null : formatWire(limitCents) });
    } else {
      onCorrect({ target: Number(target), reason: reason.trim() });
    }
  }

  return (
    <Modal title={t.accounts[action.kind]} className="max-w-md" onClose={() => { if (!busy) onClose(); }}>
      <form onSubmit={submit} className="space-y-2">
        {action.kind === 'edit' ? (
          <>
            <Field label={t.checkout.customerName}>
              <input className="input w-full" value={name} maxLength={255} disabled={busy} onChange={event => setName(event.target.value)} />
            </Field>
            <Field label={t.accounts.phone}>
              <input type="tel" className="input w-full" value={phone} maxLength={64} disabled={busy} onChange={event => setPhone(event.target.value)} />
            </Field>
            <Field label={t.accounts.note}>
              <textarea className="textarea w-full" value={note} maxLength={4000} disabled={busy} onChange={event => setNote(event.target.value)} />
            </Field>
            <Field label={t.accounts.limit} hint={!validLimit ? t.debts.invalidAmount : undefined}>
              <input className="input w-full" inputMode="decimal" value={limit} disabled={busy} onChange={event => setLimit(event.target.value)} />
            </Field>
          </>
        ) : (
          <>
            {action.kind === 'merge' && <p>{t.accounts.confirmMerge}</p>}
            {action.kind === 'reverse' && <p>{t.accounts.confirmReverse}</p>}
            {(action.kind === 'move' || action.kind === 'merge') && (
              <Field label={action.kind === 'move' ? t.accounts.destination : t.accounts.mergeTarget}>
                <select className="select w-full" value={target} required disabled={busy} onChange={event => setTarget(event.target.value)}>
                  <option value="" disabled>{t.accounts.pick}</option>
                  {options.map(option => <option key={option.id} value={option.id}>{option.label}</option>)}
                </select>
              </Field>
            )}
            <Field label={t.accounts.reason}>
              <textarea className="textarea w-full" value={reason} maxLength={120} disabled={busy} onChange={event => setReason(event.target.value)} />
            </Field>
          </>
        )}
        {error && <ErrorAlert message={error} />}
        <div className="modal-action">
          <Button className="btn-sm" disabled={busy} onClick={onClose}>{t.common.cancel}</Button>
          <Button className="btn-primary btn-sm" type="submit" disabled={!canSave} loading={busy}>{t.common.save}</Button>
        </div>
      </form>
    </Modal>
  );
}
