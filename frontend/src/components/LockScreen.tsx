import { useState } from 'react';
import { useAuth } from '../auth/AuthContext';
import { useLanguage } from '../i18n/useLanguage';
import { passwordErrorMessage } from '../utils/loginProblem';
import { Button, Field } from './ui';

/** Covers the till after the idle time. The same person types their password, or someone else signs in. */
export default function LockScreen() {
  const { t } = useLanguage();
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
      setError(passwordErrorMessage(err, t));
      setPassword('');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div role="dialog" aria-modal="true" aria-labelledby="lock-title" className="fixed inset-0 z-50 flex items-center justify-center bg-base-100 p-4">
      <form onSubmit={(e) => void handleSubmit(e)} className="card w-full max-w-sm bg-base-200" noValidate>
        <div className="card-body">
          <h1 id="lock-title" className="card-title">{t.auth.lockedTitle}</h1>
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
        </div>
      </form>
    </div>
  );
}
