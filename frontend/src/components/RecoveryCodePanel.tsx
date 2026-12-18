import { useCallback, useState } from 'react';
import { api, apiErrorCode, errorMessage } from '../api/client';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { formatDateTime } from '../utils/dates';
import RecoveryCodeNotice from './RecoveryCodeNotice';
import { Button, ErrorAlert, Field, Modal, Panel } from './ui';

/** Settings: when the owner recovery code was made, and making a new one that replaces it. */
export default function RecoveryCodePanel() {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const status = useLoad(useCallback(() => api.recoveryCodeGet(), []), { created_at: null, username: null });
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [code, setCode] = useState<string | null>(null);

  function close() {
    setOpen(false);
    setPassword('');
    setError(null);
    setCode(null);
  }

  async function handleMake(e: React.FormEvent) {
    e.preventDefault();
    if (password === '') {
      setError(t.auth.needPassword);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const made = await api.recoveryCodeCreate(password);
      setPassword('');
      setCode(made.recovery_code);
      void status.reload();
    } catch (err) {
      setError(apiErrorCode(err) === 'invalid_credentials' ? t.auth.loginFailed : errorMessage(err, t));
    } finally {
      setBusy(false);
    }
  }

  const { created_at: createdAt, username } = status.data;
  return (
    <Panel title={t.recoveryCode.settingsTitle}>
      {status.error && <ErrorAlert message={status.error} onRetry={() => void status.reload()} />}
      {!status.loading && !status.error && (
        <p className="text-sm">
          {createdAt !== null && username !== null
            ? t.recoveryCode.madeOn
              .replace('{username}', () => username)
              .replace('{date}', () => formatDateTime(createdAt, settings.timeZone))
            : t.recoveryCode.none}
        </p>
      )}
      <div>
        <Button className="btn-sm" onClick={() => setOpen(true)}>{t.recoveryCode.make}</Button>
      </div>
      {open && (
        <Modal title={t.recoveryCode.settingsTitle} onClose={close} className="max-w-md">
          {code === null ? (
            <form onSubmit={(e) => void handleMake(e)} noValidate className="flex flex-col gap-2 py-2">
              <p className="text-sm">{t.recoveryCode.makeHint}</p>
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
                  aria-invalid={error !== null}
                />
              </Field>
              {error !== null && <p role="alert" className="text-sm text-error">{error}</p>}
              <div className="modal-action">
                <button type="button" className="btn btn-sm" disabled={busy} onClick={close}>{t.common.cancel}</button>
                <Button type="submit" className="btn-primary btn-sm" loading={busy}>{t.recoveryCode.make}</Button>
              </div>
            </form>
          ) : (
            <div className="py-2">
              <RecoveryCodeNotice code={code} onDone={close} />
            </div>
          )}
        </Modal>
      )}
    </Panel>
  );
}
