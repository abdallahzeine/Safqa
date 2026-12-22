import { useState } from 'react';
import { api, apiErrorCode, backendError } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import BootCard from '../components/BootCard';
import CandidateConfirm from '../components/CandidateConfirm';
import type { Candidate } from '../components/CandidateSummary';
import RecoveryCodeNotice from '../components/RecoveryCodeNotice';
import { useBanner } from '../components/useBanner';
import { Button, Choice, Field } from '../components/ui';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { rememberRestored } from '../utils/restoredNotice';
import { refusedSetupFields, validateNewShop } from '../utils/setupForm';
import type { NewShopErrors } from '../utils/setupForm';

type NewShopFields = { shopName: string; currency: string; username: string; password: string; confirm: string };

const EMPTY_FORM: NewShopFields = { shopName: '', currency: 'SYP', username: '', password: '', confirm: '' };

/** The first-run form: shop name, language, currency and the owner's name and password. */
function NewShopForm({ onBack }: { onBack: () => void }) {
  const { lang, t, setLanguage } = useLanguage();
  const { formatError } = useFormat();
  const { refreshStatus } = useAuth();
  const { showError, clearError } = useBanner();
  const [form, setForm] = useState<NewShopFields>(EMPTY_FORM);
  const [errors, setErrors] = useState<NewShopErrors>({});
  const [busy, setBusy] = useState(false);
  // The one-time recovery code of the shop just made; the login screen follows once it is written down.
  const [recoveryCode, setRecoveryCode] = useState<string | null>(null);

  function change(patch: Partial<NewShopFields>) {
    setForm((current) => ({ ...current, ...patch }));
  }

  function errorText(field: keyof NewShopErrors) {
    const code = errors[field];
    if (code === undefined) return null;
    const text = t.setup.errors[code as keyof typeof t.setup.errors] ?? t.setup.errors.invalid;
    return (
      <p role="alert" className="text-sm text-error">
        {text}
      </p>
    );
  }

  const inputClass = (field: keyof NewShopErrors) => `input w-full${errors[field] === undefined ? '' : ' input-error'}`;

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    // The language on screen is the shop's language: the choice below switches the screen at once.
    const result = validateNewShop({ ...form, language: lang });
    if (!result.ok) {
      setErrors(result.errors);
      return;
    }
    setErrors({});
    clearError();
    setBusy(true);
    try {
      const created = await api.setupCreate(result.input);
      setRecoveryCode(created.recovery_code);
    } catch (err) {
      const refused = apiErrorCode(err) === 'validation' ? refusedSetupFields(backendError(err)?.fields) : {};
      if (Object.keys(refused).length > 0) setErrors(refused);
      else showError(formatError(err));
      // Someone already set the shop up: show where the app really is.
      if (apiErrorCode(err) === 'setup_already_completed') await refreshStatus();
    } finally {
      setBusy(false);
    }
  }

  if (recoveryCode !== null) {
    return (
      <BootCard title={t.setup.newShop} showLanguageSwitch={false}>
        {/* The shop is ready, so Continue lands on the login screen. */}
        <RecoveryCodeNotice code={recoveryCode} onDone={() => void refreshStatus()} />
      </BootCard>
    );
  }

  return (
    <BootCard title={t.setup.newShop} showLanguageSwitch={false}>
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-1" noValidate>
        <p className="text-sm opacity-70">{t.setup.newShopHint}</p>
        <Field label={t.forms.shopName}>
          <input className={inputClass('shopName')} value={form.shopName} onChange={(e) => change({ shopName: e.target.value })} />
          {errorText('shopName')}
        </Field>
        <Field label={t.setup.language}>
          <Choice
            value={lang}
            options={[
              { id: 'ar', label: t.shell.switchToArabic },
              { id: 'en', label: t.shell.switchToEnglish },
            ]}
            onChange={setLanguage}
          />
          {errorText('language')}
        </Field>
        <Field label={t.forms.currency}>
          <input
            dir="ltr"
            maxLength={12}
            className={inputClass('currency')}
            value={form.currency}
            onChange={(e) => change({ currency: e.target.value })}
          />
          {errorText('currency')}
        </Field>
        <Field label={t.setup.ownerUsername}>
          <input
            className={inputClass('username')}
            value={form.username}
            onChange={(e) => change({ username: e.target.value })}
            autoComplete="username"
          />
          {errorText('username')}
        </Field>
        <Field label={t.auth.password}>
          <input
            type="password"
            className={inputClass('password')}
            value={form.password}
            onChange={(e) => change({ password: e.target.value })}
            autoComplete="new-password"
          />
          {errorText('password') ?? <p className="text-sm opacity-70">{t.auth.passwordRule}</p>}
        </Field>
        <Field label={t.auth.confirmPassword}>
          <input
            type="password"
            className={inputClass('confirm')}
            value={form.confirm}
            onChange={(e) => change({ confirm: e.target.value })}
            autoComplete="new-password"
          />
          {errorText('confirm')}
        </Field>
        <div className="mt-2 flex flex-wrap justify-end gap-2">
          <button type="button" className="btn" disabled={busy} onClick={onBack}>
            {t.setup.back}
          </button>
          <Button type="submit" className="btn-primary" loading={busy}>
            {t.setup.createShop}
          </Button>
        </div>
      </form>
    </BootCard>
  );
}

type Kind = 'import' | 'restore';

/** The very first screen: start a new shop, bring in the old shop's data, or restore a Safqa backup. */
export default function SetupPage() {
  const { t, lang } = useLanguage();
  const { formatError } = useFormat();
  const { refreshStatus } = useAuth();
  const { showError, clearError } = useBanner();
  const [view, setView] = useState<'choose' | 'new'>('choose');
  const [picking, setPicking] = useState<Kind | null>(null);
  // The file the owner picked, waiting for the owner's name and password from that file.
  const [pending, setPending] = useState<{ kind: Kind; candidate: Candidate } | null>(null);

  async function handlePick(kind: Kind) {
    setPicking(kind);
    clearError();
    try {
      const picked = await (kind === 'import' ? api.importPrepare({ language: lang }) : api.restorePrepare({ language: lang }));
      // null: the owner closed the file dialog. Nothing to do.
      if (picked !== null) setPending({ kind, candidate: picked });
    } catch (err) {
      showError(formatError(err));
    } finally {
      setPicking(null);
    }
  }

  function cancelPending(picked: Candidate) {
    setPending(null);
    // If this fails the choice simply expires on its own.
    void api.candidateDiscard(picked.candidate_id).catch(() => {});
  }

  async function handleApply(kind: Kind, picked: Candidate, login: { username: string; password: string }) {
    clearError();
    try {
      const input = { candidate_id: picked.candidate_id, ...login };
      if (kind === 'import') await api.importApply(input);
      else {
        await api.restoreApply(input);
        if (picked.backup_created_at !== null) rememberRestored(picked.backup_created_at, picked.time_zone);
      }
    } catch (err) {
      const code = apiErrorCode(err);
      if (code === 'invalid_credentials' || code === 'validation') return code;
      showError(formatError(err));
      setPending(null);
      await refreshStatus();
      return;
    }
    // The old data or the backup is in, so this lands on the login screen.
    await refreshStatus();
  }

  if (pending !== null) {
    const { kind, candidate } = pending;
    const restoring = kind === 'restore';
    return (
      <BootCard title={restoring ? t.backup.restoreTitle : t.setup.importTitle}>
        <CandidateConfirm
          candidate={candidate}
          hint={restoring ? t.recovery.ownerHint : t.setup.ownerLoginHint}
          notes={
            restoring ? (
              <div role="alert" className="alert alert-warning alert-soft">
                <span>{t.setup.restoreWarning}</span>
              </div>
            ) : (
              <p className="text-sm">{t.setup.emptyPasswordNote}</p>
            )
          }
          confirmLabel={restoring ? t.recovery.confirmRestore : t.setup.importConfirm}
          onConfirm={(login) => handleApply(kind, candidate, login)}
          onCancel={() => cancelPending(candidate)}
        />
      </BootCard>
    );
  }

  if (view === 'new') return <NewShopForm onBack={() => setView('choose')} />;

  return (
    <BootCard title={t.setup.title}>
      <p className="text-sm opacity-70">{t.setup.intro}</p>
      <ul className="menu menu-lg w-full gap-1 rounded-box bg-base-100">
        <li>
          <button
            type="button"
            className="flex flex-col items-start gap-1 text-start"
            disabled={picking !== null}
            onClick={() => setView('new')}
          >
            <span className="font-bold">{t.setup.newShop}</span>
            <span className="text-sm whitespace-normal opacity-70">{t.setup.newShopHint}</span>
          </button>
        </li>
        <li>
          <button
            type="button"
            className="flex flex-col items-start gap-1 text-start"
            disabled={picking !== null}
            onClick={() => void handlePick('import')}
          >
            <span className="flex items-center gap-2 font-bold">
              {picking === 'import' && <span className="loading loading-spinner loading-xs" />}
              {t.setup.importOld}
            </span>
            <span className="text-sm whitespace-normal opacity-70">{t.setup.importHint}</span>
          </button>
        </li>
        <li>
          <button
            type="button"
            className="flex flex-col items-start gap-1 text-start"
            disabled={picking !== null}
            onClick={() => void handlePick('restore')}
          >
            <span className="flex items-center gap-2 font-bold">
              {picking === 'restore' && <span className="loading loading-spinner loading-xs" />}
              {t.setup.restoreBackup}
            </span>
            <span className="text-sm whitespace-normal opacity-70">{t.setup.restoreHint}</span>
          </button>
        </li>
      </ul>
    </BootCard>
  );
}
