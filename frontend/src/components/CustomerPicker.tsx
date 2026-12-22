import { useState, type KeyboardEvent, type Ref } from 'react';
import { api } from '../api/client';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { accountLabel, duplicateCustomerNames, matchingAccounts, searchEnter, type CustomerAccount } from '../utils/customerNames';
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
  const { t, lang } = useLanguage();
  const { money, formatError } = useFormat();
  const [draft, setDraft] = useState<{ name: string; phone: string; note: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [duplicateNames, setDuplicateNames] = useState<string[] | null>(null);
  const matches = selected === undefined ? matchingAccounts(query, accounts) : [];
  const chosen = accounts.find(account => account.id === selected);

  function openForm(name: string) {
    setError(null);
    setDuplicateNames(null);
    setDraft({ name, phone: '', note: '' });
  }

  // True for an Enter to act on. A held key is swallowed, so it cannot pick a customer and then save the sale.
  function freshEnter(event: KeyboardEvent<HTMLInputElement>): boolean {
    if (event.key !== 'Enter' || event.nativeEvent.isComposing) return false;
    if (event.repeat) event.preventDefault();
    return !event.repeat;
  }

  function onSearchKey(event: KeyboardEvent<HTMLInputElement>) {
    if (!freshEnter(event)) return;
    const next = searchEnter(query, matches, selected);
    if (next.kind === 'submit') return;
    event.preventDefault();
    if (next.kind === 'select') onSelect(next.account);
    else if (next.kind === 'new') openForm(next.name);
  }

  function onNewCustomerKey(event: KeyboardEvent<HTMLInputElement>) {
    if (!freshEnter(event)) return;
    event.preventDefault();
    void create();
  }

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
      setError(formatError(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="space-y-2">
      {!draft && (
        <Field label={t.accounts.search}>
          <input ref={inputRef} className="input w-full" type="search" value={query}
            disabled={disabled || saving} onChange={event => onSearch(event.target.value)} onKeyDown={onSearchKey} />
        </Field>
      )}
      {chosen && <p className="text-sm">{accountLabel(chosen)} · <bdi className="whitespace-nowrap">{money(chosen.balance)}</bdi></p>}
      {!draft && selected === undefined && (
        <>
          <ul className="menu menu-md w-full max-h-48 flex-nowrap overflow-y-auto rounded-box bg-base-200/50 p-1">
            {matches.map(account => (
              <li key={account.id}>
                <button type="button" className="flex justify-between gap-3" disabled={disabled}
                  onClick={() => onSelect(account)}>
                  <bdi className="min-w-0 text-start">{accountLabel(account)}</bdi>
                  <bdi className="shrink-0 whitespace-nowrap tabular-nums">{money(account.balance)}</bdi>
                </button>
              </li>
            ))}
          </ul>
          <Button disabled={disabled} onClick={() => openForm(query.trim())}>{t.accounts.new}</Button>
        </>
      )}
      {draft && (
        <div className="space-y-2">
          <Field label={t.checkout.customerName}>
            <input className="input w-full" value={draft.name} maxLength={255} disabled={saving || disabled} autoFocus
              onChange={event => { setDraft({ ...draft, name: event.target.value }); setDuplicateNames(null); }}
              onKeyDown={onNewCustomerKey} />
          </Field>
          <Field label={t.accounts.phone}>
            <input type="tel" className="input w-full" value={draft.phone} maxLength={64} disabled={saving || disabled}
              onChange={event => setDraft({ ...draft, phone: event.target.value })} onKeyDown={onNewCustomerKey} />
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
          <div className="flex flex-wrap justify-end gap-2">
            <Button disabled={saving} onClick={() => { setDraft(null); setError(null); setDuplicateNames(null); }}>{t.common.cancel}</Button>
            <Button className="btn-primary" loading={saving} disabled={disabled || !draft.name.trim()}
              onClick={() => void create()}>{t.accounts.saveNew}</Button>
          </div>
        </div>
      )}
      {error && <ErrorAlert message={error} />}
    </div>
  );
}
