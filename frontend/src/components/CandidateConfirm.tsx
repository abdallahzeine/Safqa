import { useState } from 'react';
import type { ReactNode } from 'react';
import { useLanguage } from '../i18n/useLanguage';
import CandidateSummary from './CandidateSummary';
import type { Candidate } from './CandidateSummary';
import { Button, Field } from './ui';

type CredentialError = 'invalid_credentials' | 'validation';

/**
 * A picked file with the owner's name and password under it, ready to be applied.
 * `onConfirm` returns a retryable error for the form and handles other errors itself.
 */
export default function CandidateConfirm({
  candidate,
  hint,
  notes,
  confirmLabel,
  confirmClass = 'btn-primary',
  onConfirm,
  onCancel,
}: {
  candidate: Candidate;
  /** One line above the name and password fields. */
  hint: string;
  /** Plain-words notes that must be read before pressing the button. */
  notes: ReactNode;
  confirmLabel: string;
  confirmClass?: string;
  onConfirm: (login: { username: string; password: string }) => Promise<CredentialError | undefined>;
  onCancel: () => void;
}) {
  const { t } = useLanguage();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [credentialError, setCredentialError] = useState<CredentialError | null>(null);
  const [busy, setBusy] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setCredentialError(null);
    setBusy(true);
    try {
      const error = await onConfirm({ username: username.trim(), password });
      setCredentialError(error ?? null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3" noValidate>
      <CandidateSummary candidate={candidate} />
      {notes}
      <p className="text-sm">{hint}</p>
      <Field label={t.auth.username}>
        <input
          className="input w-full"
          value={username}
          onChange={(e) => {
            setUsername(e.target.value);
            setCredentialError(null);
          }}
          autoComplete="username"
          readOnly={busy}
        />
      </Field>
      <Field label={t.auth.password}>
        <input
          type="password"
          className={credentialError === null ? 'input w-full' : 'input input-error w-full'}
          value={password}
          onChange={(e) => {
            setPassword(e.target.value);
            setCredentialError(null);
          }}
          autoComplete="current-password"
          readOnly={busy}
          aria-invalid={credentialError !== null}
          aria-describedby={credentialError === null ? undefined : 'candidate-credential-error'}
        />
        {credentialError !== null && (
          <p id="candidate-credential-error" role="alert" className="text-error">{t.errors[credentialError]}</p>
        )}
      </Field>
      <div className="flex flex-wrap justify-end gap-2">
        <button type="button" className="btn" disabled={busy} onClick={onCancel}>
          {t.common.cancel}
        </button>
        <Button type="submit" className={confirmClass} loading={busy}>
          {confirmLabel}
        </Button>
      </div>
    </form>
  );
}
