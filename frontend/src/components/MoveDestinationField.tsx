import { useCallback, useState } from 'react';
import { api } from '../api/client';
import type { Debt } from '../api/contracts';
import { useDebounced, useLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { accountLabel } from '../utils/customerNames';
import { moveChoices, moveRequest } from '../utils/moveDestinations';
import { ErrorAlert, Field } from './ui';

const NOTHING_YET = { rows: [], next_offset: null };

/**
 * The "Destination debt" choice of the Move payment dialog. It lists the 20 newest open debts and
 * has a search box for a customer's name or phone, so a shop with thousands of open debts never
 * loads them all. Typing reloads the list after a short pause. `leaving` is the debt the payment is
 * moving away from, which is never offered.
 */
export default function MoveDestinationField({ leaving, target, disabled, onTarget }: {
  leaving: number;
  target: string;
  disabled: boolean;
  onTarget: (id: string) => void;
}) {
  const { t } = useLanguage();
  const { money } = useFormat();
  const [search, setSearch] = useState('');
  const [chosen, setChosen] = useState<Debt | null>(null);
  const settled = useDebounced(search);
  const fetchDebts = useCallback(() => api.debtsPage(moveRequest(settled)), [settled]);
  const found = useLoad(fetchDebts, NOTHING_YET);
  const choices = moveChoices(found.data.rows, leaving, chosen);
  const { reload } = found;

  return (
    <>
      <Field label={t.accounts.search}>
        <input type="search" className="input w-full" aria-label={t.accounts.search} value={search}
          disabled={disabled} onChange={(event) => setSearch(event.target.value)} />
      </Field>
      <Field label={t.accounts.destination} hint={t.debts.moveSearchHint}>
        <select className="select w-full" value={target} required disabled={disabled} aria-busy={found.loading}
          onChange={(event) => {
            onTarget(event.target.value);
            setChosen(choices.find((debt) => String(debt.id) === event.target.value) ?? null);
          }}>
          <option value="" disabled>{t.accounts.pick}</option>
          {choices.map((debt) => (
            <option key={debt.id} value={debt.id}>
              {/* Each part is isolated, or an amount after a Latin name is drawn apart from its currency. */}
              {`#${debt.id} · \u2068${accountLabel({ name: debt.customer_name, phone: debt.customer_phone ?? null })}\u2069 · \u2068${money(debt.remaining_balance)}\u2069`}
            </option>
          ))}
        </select>
      </Field>
      {found.error && <ErrorAlert message={found.error} onRetry={() => void reload()} />}
      {!found.loading && !found.error && choices.length === 0 && <p className="text-sm">{t.common.noResults}</p>}
    </>
  );
}
