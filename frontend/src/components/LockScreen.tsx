import { useState } from 'react';
import { apiErrorCode } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { Button, Field } from './ui';

/** Covers the till after the idle time. The same person types their password, or someone else signs in. */
export default function LockScreen() {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const { user, unlock, logout } = useAuth();
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (password === '') {
      setError(t.auth.needPassword);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await unlock(password);
    } catch (err) {
      // The name is already on the screen, so only the password can be wrong.
      setError(apiErrorCode(err) === 'invalid_credentials' ? t.auth.wrongPassword : formatError(err));
      setPassword('');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div role="dialog" aria-modal="true" aria-labelledby="lock-title" className="modal modal-open bg-base-100">
      <form onSubmit={(e) => void handleSubmit(e)} className="modal-box flex max-w-sm flex-col gap-2 bg-base-200 text-sm" noValidate>
        <h1 id="lock-title" className="text-lg font-bold">{t.auth.lockedTitle}</h1>
        <p className="text-sm">{t.auth.lockedHint.replace('{username}', () => user?.username ?? '')}</p>
        <Field label={t.auth.password}>
          <input
            type="password"
            className={error === null ? 'input w-full' : 'input input-error w-full'}
            value={password}
            onChange={(e) => {
              setPassword(e.target.value);
              setError(null);
            }}
            autoComplete="current-password"
            autoFocus
            aria-invalid={error !== null}
          />
        </Field>
        {error !== null && <p role="alert" className="text-sm text-error">{error}</p>}
        <Button type="submit" className="btn-primary mt-2" loading={busy}>
          {t.auth.unlock}
        </Button>
        <button type="button" className="btn btn-ghost btn-sm" disabled={busy} onClick={() => void logout()}>
          {t.auth.switchUser}
        </button>
      </form>
    </div>
  );
}
