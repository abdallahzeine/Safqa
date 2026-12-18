import { useState, type Ref } from 'react';
import { api, errorMessage } from '../api/client';
import { useLanguage } from '../i18n/useLanguage';
import { accountLabel, duplicateCustomerNames, matchingAccounts, type CustomerAccount } from '../utils/customerNames';
import { formatMoney } from '../utils/format';
import { Button, ErrorAlert, Field } from './ui';

type Props = {
  accounts: CustomerAccount[];
  query: string;
  selected: number | undefined;
  disabled?: boolean;
  inputRef?: Ref<HTMLInputElement>;
  onSearch: (query: string) => void;
  onSelect: (account: CustomerAccount) => void;
};

export default function CustomerPicker({ accounts, query, selected, disabled, inputRef, onSearch, onSelect }: Props) {
  const { t, lang, currency } = useLanguage();
  const [draft, setDraft] = useState<{ name: string; phone: string; note: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [duplicateNames, setDuplicateNames] = useState<string[] | null>(null);
  const matches = selected === undefined ? matchingAccounts(query, accounts) : [];
  const chosen = accounts.find(account => account.id === selected);

  async function create() {
    if (!draft || !draft.name.trim() || saving) return;
    if (duplicateNames === null) {
      const existing = duplicateCustomerNames(draft.name, accounts.map(account => account.name));
      if (existing.length > 0) {
        setDuplicateNames(existing);
        return;
      }
    }
    setError(null);
    setSaving(true);
    try {
      onSelect(await api.createCustomer(draft));
      setDraft(null);
      setDuplicateNames(null);
    } catch (err) {
      setError(errorMessage(err, t));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="space-y-2">
      <Field label={t.accounts.search}>
        <input ref={inputRef} className="input w-full" type="search" value={query}
          disabled={disabled || saving} onChange={event => onSearch(event.target.value)} />
      </Field>
      {chosen && <p className="text-sm">{accountLabel(chosen)} · {formatMoney(chosen.balance, lang, currency)}</p>}
      {!draft && selected === undefined && (
        <>
          <ul className="list max-h-28 overflow-y-auto">
            {matches.map(account => (
              <li key={account.id}>
                <Button className="btn-ghost btn-sm h-auto w-full justify-between py-1 text-start" disabled={disabled}
                  onClick={() => onSelect(account)}>
                  <bdi>{accountLabel(account)}</bdi>
                  <bdi>{formatMoney(account.balance, lang, currency)}</bdi>
                </Button>
              </li>
            ))}
          </ul>
          <Button className="btn-sm" disabled={disabled} onClick={() => {
            setError(null);
            setDuplicateNames(null);
            setDraft({ name: query.trim(), phone: '', note: '' });
          }}>{t.accounts.new}</Button>
        </>
      )}
      {draft && (
        <div className="space-y-2">
          <Field label={t.checkout.customerName}>
            <input className="input w-full" value={draft.name} maxLength={255} disabled={saving || disabled}
              onChange={event => { setDraft({ ...draft, name: event.target.value }); setDuplicateNames(null); }} />
          </Field>
          <Field label={t.accounts.phone}>
            <input type="tel" className="input w-full" value={draft.phone} maxLength={64} disabled={saving || disabled}
              onChange={event => setDraft({ ...draft, phone: event.target.value })} />
          </Field>
          <Field label={t.accounts.note}>
            <textarea className="textarea w-full" value={draft.note} maxLength={4000} disabled={saving || disabled}
              onChange={event => setDraft({ ...draft, note: event.target.value })} />
          </Field>
          {duplicateNames && (
            <div role="alert" className="alert alert-warning alert-soft text-sm">
              <span>{t.accounts.duplicateWarning.replace('{names}', () => duplicateNames.join(lang === 'ar' ? '، ' : ', '))}</span>
            </div>
          )}
          <Button className="btn-sm" disabled={saving} onClick={() => { setDraft(null); setError(null); setDuplicateNames(null); }}>{t.common.cancel}</Button>
          <Button className="btn-primary btn-sm" loading={saving} disabled={disabled || !draft.name.trim()}
            onClick={() => void create()}>{t.accounts.new}</Button>
        </div>
      )}
      {error && <ErrorAlert message={error} />}
    </div>
  );
}
