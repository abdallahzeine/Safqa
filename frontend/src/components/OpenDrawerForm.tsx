import { useState } from 'react';
import { apiErrorCode, errorMessage } from '../api/client';
import { runWithRecovery } from '../api/runWithRecovery';
import { useAuth } from '../auth/AuthContext';
import { useLanguage } from '../i18n/useLanguage';
import { formatMoney } from '../utils/format';
import { formatWire, parseMoney } from '../utils/money';
import { Banner } from './Banner';
import { useBanner } from './useBanner';
import { Button, Field } from './ui';

/**
 * The one way to open the drawer: starting cash, an optional note, then `register_open` as a
 * recorded write (a new reference each press, a lost reply is looked up before anything is said).
 * Used by the Register page and by the selling screen's "Open drawer" dialog.
 *
 * `onChanged` runs when the drawer may now be in another state: Rust saved it, the lost reply was
 * looked up (saved or still pending), or Rust said a drawer was already open. The page reloads there.
 *
 * No "opened" message: the page showing the open drawer is the confirmation. A refusal shows inside the
 * form (the form may sit in a dialog); a lost reply goes to the page banner, because the form is done.
 */
export default function OpenDrawerForm({
  lastCounted,
  onChanged,
  onCancel,
}: {
  lastCounted: string | null;
  onChanged: () => void | Promise<void>;
  /** When given, a Cancel button sits beside Open (for the dialog). */
  onCancel?: () => void;
}) {
  const { t, lang, currency } = useLanguage();
  const { recorder } = useAuth();
  const { showError, clearError } = useBanner();
  const [openFloat, setOpenFloat] = useState('0.00');
  const [openNote, setOpenNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // True while we ask Rust whether a request with a lost reply was saved.
  const [checking, setChecking] = useState(false);

  // Opening cash may be zero, never below.
  const openCents = parseMoney(openFloat);

  async function handleOpen() {
    if (openCents === null || busy || !recorder) return;
    setBusy(true);
    setError(null);
    clearError();
    try {
      const note = openNote.trim();
      const input = { client_reference: crypto.randomUUID(), opening_float: formatWire(openCents), ...(note ? { note } : {}) };
      const outcome = await runWithRecovery(recorder, 'register_open', input, () => setChecking(true));
      // A lost reply that Rust never saw stays stored for the pending banner. Say so and move on.
      if (outcome.state === 'pending' || outcome.state === 'conflict') showError(errorMessage(outcome.error, t));
      setOpenNote('');
      await onChanged();
    } catch (err) {
      if (apiErrorCode(err) === 'register_already_open') {
        // The drawer is not in the state the screen showed: refresh so it shows the real one.
        // The form is done (a dialog closes), so this one goes to the page banner.
        showError(errorMessage(err, t));
        await onChanged();
      } else {
        setError(errorMessage(err, t));
      }
    } finally {
      setBusy(false);
      setChecking(false);
    }
  }

  return (
    <form
      noValidate
      className="flex max-w-2xl flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        void handleOpen();
      }}
    >
      {lastCounted !== null && (
        <p className="text-sm">{t.register.lastCounted}: <b>{formatMoney(lastCounted, lang, currency)}</b></p>
      )}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[12rem_minmax(0,1fr)]">
        <Field
          label={t.register.openingFloat}
          hint={openCents === null && <span className="text-error">{t.register.invalidAmount}</span>}
        >
          <input
            type="text"
            inputMode="decimal"
            className={`input w-full ${openCents === null ? 'input-error' : ''}`}
            value={openFloat}
            onChange={(e) => setOpenFloat(e.target.value)}
          />
        </Field>
        <Field label={t.register.openNote}>
          <input type="text" className="input w-full" value={openNote} onChange={(e) => setOpenNote(e.target.value)} />
        </Field>
      </div>
      {error !== null && (
        <Banner kind="error" onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      <div className="card-actions items-center justify-end">
        {checking &&<span className="text-xs opacity-70">{t.register.checking}</span>}
        {onCancel && (
          <button type="button" className="btn btn-sm" disabled={busy} onClick={onCancel}>
            {t.common.cancel}
          </button>
        )}
        <Button type="submit" className="btn-primary btn-sm" loading={busy} disabled={openCents === null || !recorder}>
          {t.common.open}
        </Button>
      </div>
    </form>
  );
}
