import { useState } from 'react';
import type { ReactNode } from 'react';
import { api, apiErrorCode, retryAfterSeconds } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { BannerStack } from '../components/Banner';
import { useBanner } from '../components/useBanner';
import RecoveryCodeNotice from '../components/RecoveryCodeNotice';
import { Button, Field } from '../components/ui';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { loginProblem } from '../utils/loginProblem';
import { newPasswordProblem, recoveryFormProblem } from '../utils/passwordRules';
import { restoredTime, takeRestored } from '../utils/restoredNotice';

function AuthCard({
  title,
  submitLabel = title,
  notice,
  onSubmit,
  busy,
  children,
  footer,
}: {
  title: string;
  submitLabel?: string;
  /** A line under the title (the "Restored to …" note); nothing when empty. */
  notice?: string | null;
  onSubmit: (e: React.FormEvent) => void;
  busy: boolean;
  children: ReactNode;
  /** Under the submit button, e.g. "Forgot owner password?". */
  footer?: ReactNode;
}) {
  return (
    <div className="flex min-h-screen items-center justify-center p-4">
      <form onSubmit={onSubmit} className="card w-full max-w-sm bg-base-200" noValidate>
        <div className="card-body">
          <h1 className="card-title">{title}</h1>
          <BannerStack className="" />
          {notice && (
            <div role="status" className="alert alert-success alert-soft">
              <span>{notice}</span>
            </div>
          )}
          {children}
          <Button type="submit" className="btn-primary mt-2" loading={busy}>
            {submitLabel}
          </Button>
          {footer}
        </div>
      </form>
    </div>
  );
}

type RecoverErrors = { code?: string; password?: string; confirm?: string; form?: string };

/** "Forgot owner password": the recovery code and a new password. Afterwards, the fresh code to write down. */
function RecoverForm({ onBack }: { onBack: () => void }) {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [errors, setErrors] = useState<RecoverErrors>({});
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<{ username: string; code: string } | null>(null);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problems = recoveryFormProblem({ code, password, confirm });
    const next: RecoverErrors = {};
    if (problems.code) next.code = t.auth.needCode;
    if (problems.password) next.password = t.auth.passwordTooShort;
    if (problems.confirm) next.confirm = t.auth.passwordsMismatch;
    setErrors(next);
    if (Object.keys(next).length > 0) return;
    setBusy(true);
    try {
      const recovered = await api.recover(code, password);
      setDone({ username: recovered.username, code: recovered.recovery_code });
    } catch (err) {
      const seconds = retryAfterSeconds(err);
      const errorCode = apiErrorCode(err);
      if (seconds !== null) setErrors({ form: t.auth.waitSeconds.replace('{seconds}', t.durations.seconds(seconds)) });
      else if (errorCode === 'invalid_recovery_code') setErrors({ code: formatError(err) });
      else if (errorCode === 'validation') setErrors({ password: t.auth.passwordTooShort });
      else setErrors({ form: formatError(err) });
    } finally {
      setBusy(false);
    }
  }

  if (done !== null) {
    return (
      <div className="flex min-h-screen items-center justify-center p-4">
        <div className="card w-full max-w-sm bg-base-200">
          <div className="card-body">
            <RecoveryCodeNotice
              code={done.code}
              intro={
                <div role="status" className="alert alert-success alert-soft">
                  <span>{t.auth.recoverDone.replace('{username}', () => done.username)}</span>
                </div>
              }
              onDone={onBack}
            />
          </div>
        </div>
      </div>
    );
  }

  const fieldClass = (message: string | undefined) => (message === undefined ? 'input w-full' : 'input input-error w-full');
  const fieldError = (message: string | undefined) =>
    message === undefined ? null : (
      <p role="alert" className="text-error">
        {message}
      </p>
    );
  const passwordRule = <p className="text-sm opacity-70">{t.auth.passwordRule}</p>;
  return (
    <AuthCard
      title={t.auth.recoverTitle}
      submitLabel={t.auth.recoverSubmit}
      onSubmit={(e) => void handleSubmit(e)}
      busy={busy}
      footer={
        <button type="button" className="btn btn-ghost btn-sm" disabled={busy} onClick={onBack}>
          {t.auth.backToLogin}
        </button>
      }
    >
      <p className="text-sm">{t.auth.recoverHint}</p>
      <Field label={t.recoveryCode.label}>
        <input
          dir="ltr"
          className={`${fieldClass(errors.code)} font-mono uppercase`}
          value={code}
          onChange={(e) => setCode(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          aria-invalid={errors.code !== undefined}
        />
        {fieldError(errors.code)}
      </Field>
      <Field label={t.auth.newPassword}>
        <input
          type="password"
          className={fieldClass(errors.password)}
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          autoComplete="new-password"
          aria-invalid={errors.password !== undefined}
        />
        {fieldError(errors.password) ?? passwordRule}
      </Field>
      <Field label={t.auth.confirmPassword}>
        <input
          type="password"
          className={fieldClass(errors.confirm)}
          value={confirm}
          onChange={(e) => setConfirm(e.target.value)}
          autoComplete="new-password"
          aria-invalid={errors.confirm !== undefined}
        />
        {fieldError(errors.confirm)}
      </Field>
      {errors.form !== undefined && <p role="alert" className="text-sm text-error">{errors.form}</p>}
    </AuthCard>
  );
}

/** The sign-in form. With `forceChange` (the account must pick a new password) it shows the change-password form instead. */
export default function LoginPage({ forceChange = false }: { forceChange?: boolean }) {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const { login, changePassword } = useAuth();
  const { showError, clearError } = useBanner();
  // The backup the shop was just restored to (its date and the restored shop's time zone). Read once here (reading clears it), kept until signing in.
  const [restored] = useState(takeRestored);
  const [recovering, setRecovering] = useState(false);
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [problem, setProblem] = useState<ReturnType<typeof loginProblem>>(null);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [current, setCurrent] = useState('');
  const [next1, setNext1] = useState('');
  const [next2, setNext2] = useState('');
  // What is wrong with the change-password form, at the field it belongs to.
  const [changeErrors, setChangeErrors] = useState<{ current?: string; next1?: string; next2?: string }>({});

  async function handleLogin(e: React.FormEvent) {
    e.preventDefault();
    const nextProblem = loginProblem(username, password);
    setProblem(nextProblem);
    setLoginError(null);
    if (nextProblem !== null) return;

    setBusy(true);
    try {
      const user = await login(username, password);
      // If the account must change its password, the app now shows the change form
      // (with its notice); the password just typed is the current one.
      if (user.must_change_password) setCurrent(password);
    } catch (err) {
      setLoginError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleChange(e: React.FormEvent) {
    e.preventDefault();
    clearError();
    const problem = newPasswordProblem(current, next1, next2);
    if (problem === 'too_short') {
      setChangeErrors({ next1: t.auth.passwordTooShort });
      return;
    }
    if (problem === 'mismatch') {
      setChangeErrors({ next2: t.auth.passwordsMismatch });
      return;
    }
    if (problem === 'same') {
      setChangeErrors({ next1: t.auth.passwordSame });
      return;
    }
    setChangeErrors({});
    setBusy(true);
    try {
      // Done: the app opens, which is the confirmation.
      await changePassword(current, next1);
    } catch (err) {
      const code = apiErrorCode(err);
      // The core's refusal speaks of a user name, and none is typed on this screen.
      if (code === 'invalid_credentials') setChangeErrors({ current: t.auth.wrongPassword });
      else if (code === 'validation' || code === 'same_password') setChangeErrors({ next1: formatError(err) });
      else showError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  if (forceChange) {
    const fieldClass = (message: string | undefined) => (message === undefined ? 'input w-full' : 'input input-error w-full');
    const fieldError = (message: string | undefined) =>
      message === undefined ? null : (
        <p role="alert" className="text-error">
          {message}
        </p>
      );
    return (
      <AuthCard title={t.auth.changePassword} onSubmit={handleChange} busy={busy}>
        <div role="status" className="alert alert-warning alert-soft py-2 text-sm">
          <span>{t.auth.forceChangeNotice}</span>
        </div>
        <Field label={t.auth.currentPassword}>
          <input
            type="password"
            className={fieldClass(changeErrors.current)}
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
            autoComplete="current-password"
            aria-invalid={changeErrors.current !== undefined}
          />
          {fieldError(changeErrors.current)}
        </Field>
        <Field label={t.auth.newPassword}>
          <input
            type="password"
            className={fieldClass(changeErrors.next1)}
            value={next1}
            onChange={(e) => setNext1(e.target.value)}
            autoComplete="new-password"
            aria-invalid={changeErrors.next1 !== undefined}
          />
          {fieldError(changeErrors.next1) ?? <p className="text-sm opacity-70">{t.auth.passwordRule}</p>}
        </Field>
        <Field label={t.auth.confirmPassword}>
          <input
            type="password"
            className={fieldClass(changeErrors.next2)}
            value={next2}
            onChange={(e) => setNext2(e.target.value)}
            autoComplete="new-password"
            aria-invalid={changeErrors.next2 !== undefined}
          />
          {fieldError(changeErrors.next2)}
        </Field>
      </AuthCard>
    );
  }

  if (recovering) return <RecoverForm onBack={() => setRecovering(false)} />;

  const usernameMissing = problem === 'need_username';
  const passwordMissing = problem === 'need_password';

  return (
    <AuthCard
      title={t.auth.login}
      notice={restored === null ? null : t.auth.restoredTo.replace('{date}', () => restoredTime(restored))}
      onSubmit={handleLogin}
      busy={busy}
      footer={
        <button type="button" className="btn btn-ghost btn-sm" disabled={busy} onClick={() => setRecovering(true)}>
          {t.auth.forgotPassword}
        </button>
      }
    >
      <Field label={t.auth.username}>
        <input
          className={usernameMissing ? 'input input-error w-full' : 'input w-full'}
          value={username}
          onChange={(e) => {
            setUsername(e.target.value);
            if (usernameMissing) setProblem(null);
            setLoginError(null);
          }}
          autoComplete="username"
          readOnly={busy}
          aria-invalid={usernameMissing}
          aria-describedby={usernameMissing ? 'login-username-error' : undefined}
        />
        {usernameMissing && (
          <p id="login-username-error" role="alert" className="text-error">{t.auth.needUsername}</p>
        )}
      </Field>
      <Field label={t.auth.password}>
        <input
          type="password"
          className={passwordMissing ? 'input input-error w-full' : 'input w-full'}
          value={password}
          onChange={(e) => {
            setPassword(e.target.value);
            if (passwordMissing) setProblem(null);
            setLoginError(null);
          }}
          autoComplete="current-password"
          readOnly={busy}
          aria-invalid={passwordMissing}
          aria-describedby={passwordMissing ? 'login-password-error' : undefined}
        />
        {passwordMissing && (
          <p id="login-password-error" role="alert" className="text-error">{t.auth.needPassword}</p>
        )}
      </Field>
      {loginError !== null && <p role="alert" className="text-sm text-error">{loginError}</p>}
    </AuthCard>
  );
}
