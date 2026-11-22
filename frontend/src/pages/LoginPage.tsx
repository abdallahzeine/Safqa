import { useState } from 'react';
import type { ReactNode } from 'react';
import { api, apiErrorMessage, setAuthToken } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useToast } from '../components/Toast';
import { Button, Field } from '../components/ui';
import { useLanguage } from '../i18n/useLanguage';

function AuthCard({ title, onSubmit, busy, children }: { title: string; onSubmit: (e: React.FormEvent) => void; busy: boolean; children: ReactNode }) {
  return (
    <div className="flex min-h-screen items-center justify-center p-4">
      <form onSubmit={onSubmit} className="card w-full max-w-sm bg-base-200">
        <div className="card-body">
          <h1 className="card-title">{title}</h1>
          {children}
          <Button type="submit" className="btn-primary mt-2" loading={busy}>
            {title}
          </Button>
        </div>
      </form>
    </div>
  );
}

export default function LoginPage({ initialForceChange = false }: { initialForceChange?: boolean }) {
  const { t } = useLanguage();
  const { login, refreshMustChange, user } = useAuth();
  const { pushError, pushWarning, pushSuccess } = useToast();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [forcedByLogin, setForceChange] = useState(
    () => initialForceChange || !!user?.mustChangePassword,
  );
  // Survive refresh: the backend flag (via AuthContext) also forces the change screen.
  const forceChange = forcedByLogin || initialForceChange || !!user?.mustChangePassword;
  const [current, setCurrent] = useState('');
  const [next1, setNext1] = useState('');
  const [next2, setNext2] = useState('');

  async function handleLogin(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const res = await login(username, password);
      if (res.must_change_password) {
        setForceChange(true);
        setCurrent(password);
        pushWarning(t.auth.forceChangeNotice);
      }
    } catch (err) {
      pushError(apiErrorMessage(err, t.auth.loginFailed));
    } finally {
      setBusy(false);
    }
  }

  async function handleChange(e: React.FormEvent) {
    e.preventDefault();
    if (next1.length < 8) {
      pushError(t.auth.passwordTooShort);
      return;
    }
    if (next1 !== next2) {
      pushError(t.auth.passwordsMismatch);
      return;
    }
    setBusy(true);
    try {
      const res = await api.changePassword(current, next1);
      setAuthToken(res.token);
      refreshMustChange(false);
      setForceChange(false);
      pushSuccess(t.auth.passwordChanged);
    } catch (err) {
      pushError(apiErrorMessage(err, t.auth.loginFailed));
    } finally {
      setBusy(false);
    }
  }

  if (forceChange) {
    return (
      <AuthCard title={t.auth.changePassword} onSubmit={handleChange} busy={busy}>
        <Field label={t.auth.currentPassword}>
          <input type="password" className="input w-full" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
        </Field>
        <Field label={t.auth.newPassword}>
          <input type="password" className="input w-full" value={next1} onChange={(e) => setNext1(e.target.value)} autoComplete="new-password" />
        </Field>
        <Field label={t.auth.confirmPassword}>
          <input type="password" className="input w-full" value={next2} onChange={(e) => setNext2(e.target.value)} autoComplete="new-password" />
        </Field>
      </AuthCard>
    );
  }

  return (
    <AuthCard title={t.auth.login} onSubmit={handleLogin} busy={busy}>
      <Field label={t.auth.username}>
        <input className="input w-full" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" />
      </Field>
      <Field label={t.auth.password}>
        <input type="password" className="input w-full" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" />
      </Field>
    </AuthCard>
  );
}
