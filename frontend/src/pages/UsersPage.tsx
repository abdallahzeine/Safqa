import { useCallback, useState } from 'react';
import { api, apiErrorCode, backendError, type AuditEntry, type PosUser } from '../api/client';
import type { Page } from '../api/contracts';
import { useAuth } from '../auth/AuthContext';
import { useBanner } from '../components/useBanner';
import { useEmptyText } from '../components/useEmptyText';
import { Async, Badge, Button, EmptyBox, Modal, Panel, TableBox } from '../components/ui';
import { useDebounced, useLoad, usePagedLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { auditReason, auditSentence } from '../utils/auditSentence';
import { auditRequest } from '../utils/auditRequest';
import { formatDateTime } from '../utils/dates';
import { MIN_PASSWORD_CHARACTERS } from '../utils/passwordRules';

type Role = PosUser['role'];

export default function UsersPage() {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const { settings } = useShopSettings();
  const { isAdmin, user, logout } = useAuth();
  const { showError, showWarning, clearError } = useBanner();
  const emptyMessage = useEmptyText();
  const [form, setForm] = useState<{ username: string; password: string; role: Role }>({ username: '', password: '', role: 'user' });
  // A problem with the new user's name or password, shown at that field.
  const [createError, setCreateError] = useState<{ field: 'username' | 'password'; message: string } | null>(null);
  const [resetUser, setResetUser] = useState<PosUser | null>(null);
  const [resetPw, setResetPw] = useState('');
  // Rust refused the new password: said in the reset dialog, at the password box.
  const [resetError, setResetError] = useState<string | null>(null);
  const [turnOffUser, setTurnOffUser] = useState<PosUser | null>(null);
  // The user whose role the owner is about to change, and the role they would get.
  const [roleChange, setRoleChange] = useState<{ target: PosUser; role: Role } | null>(null);
  const [busy, setBusy] = useState(false);
  const [auditSearch, setAuditSearch] = useState('');
  const debouncedAuditSearch = useDebounced(auditSearch.trim());

  const users = useLoad<PosUser[]>(useCallback(() => api.listPosUsers(), []), []);
  // The log is read 50 entries at a time, newest first, and Load more goes back through all of it.
  // A new search starts again from the first page.
  const audit = usePagedLoad<AuditEntry, Page<AuditEntry>>(
    useCallback((offset: number) => api.auditPage(auditRequest(offset, debouncedAuditSearch)), [debouncedAuditSearch]),
  );

  /**
   * Run a change, then refresh the user list and the log: the new row or the new state is the
   * confirmation. A refusal of the add-user form's name or password (`atForm`) shows at the field
   * Rust named, any other refusal in the red banner.
   */
  async function run(action: () => Promise<unknown>, atForm = false) {
    setBusy(true);
    setCreateError(null);
    clearError();
    try {
      await action();
      await Promise.all([users.reload(), audit.reload()]);
      return true;
    } catch (err) {
      const code = apiErrorCode(err);
      if (atForm && code === 'username_taken') setCreateError({ field: 'username', message: formatError(err) });
      else if (atForm && code === 'validation') {
        const field = refusedField(err);
        setCreateError({ field, message: field === 'username' ? t.setup.errors.bad_username : formatError(err) });
      }
      else showError(refusalMessage(err));
      return false;
    } finally {
      setBusy(false);
    }
  }

  /**
   * Which add-user box a `validation` refusal belongs to: the one Rust named in its `fields`. A refusal
   * that names neither the username nor the password (a field the form does not show) stays at the
   * password box.
   */
  function refusedField(err: unknown): 'username' | 'password' {
    return backendError(err)?.fields?.username !== undefined ? 'username' : 'password';
  }

  /**
   * What to say about a refusal. Rust refuses to make the shop's main owner (a superuser) a cashier with
   * a `validation` error on the `role` field, which the generic text would hide behind "some values are
   * not valid"; every other refusal has its usual message.
   */
  function refusalMessage(err: unknown): string {
    const error = backendError(err);
    if (error?.code === 'validation' && error.fields?.role !== undefined) return t.usersPage.superuserKeepsOwner;
    return formatError(err);
  }

  function editForm(change: Partial<typeof form>) {
    setCreateError(null);
    setForm((current) => ({ ...current, ...change }));
  }

  async function handleCreate(e: React.FormEvent) {
    e.preventDefault();
    if (busy) return;
    const username = form.username.trim();
    if (username === '') {
      setCreateError({ field: 'username', message: t.auth.needUsername });
      return;
    }
    if ([...form.password].length < MIN_PASSWORD_CHARACTERS) {
      setCreateError({ field: 'password', message: form.password === '' ? t.auth.needPassword : t.auth.passwordTooShort });
      return;
    }
    if (await run(() => api.createPosUser({ username, password: form.password, role: form.role }), true)) {
      setForm({ username: '', password: '', role: 'user' });
    }
  }

  function openReset(target: PosUser) {
    setResetError(null);
    setResetPw('');
    setResetUser(target);
  }

  function toggleUser(target: PosUser) {
    if (target.is_active) {
      setTurnOffUser(target);
    } else {
      void run(() => api.updatePosUser(target.id, { is_active: true }));
    }
  }

  function confirmTurnOff() {
    if (!turnOffUser || busy) return;
    const { id } = turnOffUser;
    setTurnOffUser(null);
    void run(() => api.updatePosUser(id, { is_active: false }));
  }

  function confirmRoleChange() {
    if (!roleChange || busy) return;
    const { target, role } = roleChange;
    setRoleChange(null);
    void run(() => api.updatePosUser(target.id, { role }));
  }

  async function handleReset(e: React.FormEvent) {
    e.preventDefault();
    if (!resetUser || busy) return;
    if ([...resetPw].length < MIN_PASSWORD_CHARACTERS) {
      setResetError(resetPw === '' ? t.auth.needPassword : t.auth.passwordTooShort);
      return;
    }
    const target = resetUser;
    setBusy(true);
    setResetError(null);
    clearError();
    try {
      const reply = await api.resetPassword(target.id, resetPw);
      setResetUser(null);
      setResetPw('');
      // Resetting your own password ends your session: go back to the sign-in screen, where the warning stays.
      if (reply.reauthenticate && target.id === user?.id) {
        showWarning(t.usersPage.resetSignedOut);
        await logout();
        return;
      }
      // The log below now lists the reset: that is the confirmation.
      await Promise.all([users.reload(), audit.reload()]);
    } catch (err) {
      setResetError(formatError(err));
    } finally {
      setBusy(false);
    }
  }

  if (!isAdmin) return <EmptyBox message={t.messages.forbidden} />;

  return (
    <div className="flex flex-col gap-6">
      <Panel title={t.usersPage.title}>
        <form noValidate onSubmit={handleCreate} className="join w-full flex-wrap sm:flex-nowrap">
          <input
            className={`input join-item w-full sm:min-w-0 sm:flex-1 ${createError?.field === 'username' ? 'input-error' : ''}`}
            placeholder={t.usersPage.username}
            aria-label={t.usersPage.username}
            value={form.username}
            required
            aria-invalid={createError?.field === 'username'}
            aria-describedby={createError?.field === 'username' ? 'new-user-error' : undefined}
            onChange={(e) => editForm({ username: e.target.value })}
          />
          <input
            type="password"
            className={`input join-item w-full sm:min-w-0 sm:flex-1 ${createError?.field === 'password' ? 'input-error' : ''}`}
            placeholder={t.usersPage.password}
            aria-label={t.usersPage.password}
            value={form.password}
            required
            minLength={MIN_PASSWORD_CHARACTERS}
            aria-invalid={createError?.field === 'password'}
            aria-describedby={createError === null ? 'new-password-rule' : createError.field === 'password' ? 'new-user-error' : undefined}
            onChange={(e) => editForm({ password: e.target.value })}
          />
          <select className="select join-item w-full sm:w-44 sm:shrink-0" aria-label={t.usersPage.role} value={form.role} onChange={(e) => editForm({ role: e.target.value === 'admin' ? 'admin' : 'user' })}>
            <option value="user">{t.status.user}</option>
            <option value="admin">{t.status.admin}</option>
          </select>
          <Button type="submit" className="btn-primary join-item sm:shrink-0" loading={busy}>
            {t.usersPage.addUser}
          </Button>
        </form>
        {createError ? (
          <p id="new-user-error" role="alert" className="text-sm text-error">
            {createError.message}
          </p>
        ) : (
          <p id="new-password-rule" className="text-sm opacity-70">{t.auth.passwordRule}</p>
        )}
        <Async
          loading={users.loading}
          error={users.error}
          onRetry={() => void users.reload()}
          empty={users.data.length === 0}
          emptyText={emptyMessage('users', false)}
          rows={3}
        >
          <TableBox>
            <table className="table table-sm">
              <thead>
                <tr>
                  <th>{t.usersPage.username}</th>
                  <th>{t.usersPage.role}</th>
                  <th>{t.usersPage.active}</th>
                  <th className="text-end">{t.tables.actions}</th>
                </tr>
              </thead>
              <tbody>
                {users.data.map((u) => (
                  <tr key={u.id}>
                    <td className="font-medium">{u.username}</td>
                    <td>
                      <Badge code={u.role}>{t.status[u.role]}</Badge>
                    </td>
                    <td>
                      <Badge code={u.is_active ? 'active' : 'inactive'}>{u.is_active ? t.status.active : t.status.inactive}</Badge>
                    </td>
                    <td>
                      <div className="flex justify-end gap-2">
                        <button
                          type="button"
                          className="btn btn-ghost btn-xs"
                          disabled={busy}
                          onClick={() => toggleUser(u)}
                        >
                          {u.is_active ? t.usersPage.turnOff : t.usersPage.turnOn}
                        </button>
                        {/* Not on your own row: changing your own role would take your owner pages away mid-session. */}
                        {u.id !== user?.id && (
                          <button
                            type="button"
                            className="btn btn-ghost btn-xs"
                            disabled={busy}
                            onClick={() => setRoleChange({ target: u, role: u.role === 'admin' ? 'user' : 'admin' })}
                          >
                            {u.role === 'admin' ? t.usersPage.makeCashier : t.usersPage.makeOwner}
                          </button>
                        )}
                        <button type="button" className="btn btn-ghost btn-xs" onClick={() => openReset(u)}>
                          {t.usersPage.resetPassword}
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>
        </Async>
      </Panel>

      <Panel title={t.audit.title}>
        <input
          type="search"
          className="input input-sm w-full sm:max-w-md"
          aria-label={t.audit.searchPlaceholder}
          placeholder={t.audit.searchPlaceholder}
          value={auditSearch}
          onChange={(e) => setAuditSearch(e.target.value)}
        />
        <Async
          loading={audit.loading}
          error={audit.error}
          onRetry={() => void audit.reload()}
          empty={audit.rows.length === 0}
          emptyText={emptyMessage('audit', debouncedAuditSearch !== '')}
          rows={4}
        >
          <TableBox>
            <table className="table table-sm">
              <thead>
                <tr>
                  <th>{t.audit.time}</th>
                  <th>{t.audit.who}</th>
                  <th>{t.audit.what}</th>
                </tr>
              </thead>
              <tbody>
                {audit.rows.map((a) => {
                  const reason = auditReason(a.details);
                  return (
                    <tr key={a.id}>
                      <td className="text-xs whitespace-nowrap"><bdi dir="ltr">{formatDateTime(a.occurred_at, settings.timeZone)}</bdi></td>
                      <td><bdi>{a.username ?? '—'}</bdi></td>
                      <td>
                        {auditSentence(a, t).replace(/#\d+/g, '\u2066$&\u2069')}
                        {reason !== null && <div className="text-xs opacity-70">{t.audit.reason.replace('{reason}', () => reason)}</div>}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </TableBox>
        </Async>
        {!audit.loading && !audit.error && audit.nextOffset !== null && (
          <div className="flex justify-center">
            <Button className="btn-outline btn-sm" loading={audit.loadingMore} onClick={() => void audit.loadMore()}>
              {t.common.loadMore}
            </Button>
          </div>
        )}
      </Panel>

      {turnOffUser && (
        <Modal
          title={t.usersPage.turnOff}
          onClose={() => setTurnOffUser(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn" onClick={() => setTurnOffUser(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error" disabled={busy} onClick={confirmTurnOff}>
                {t.usersPage.turnOff}
              </Button>
            </>
          }
        >
          <p className="mt-4">{t.usersPage.turnOffConfirm.replace('{name}', () => turnOffUser.username)}</p>
        </Modal>
      )}

      {roleChange && (
        <Modal
          title={roleChange.role === 'admin' ? t.usersPage.makeOwner : t.usersPage.makeCashier}
          onClose={() => setRoleChange(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn" onClick={() => setRoleChange(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-primary" disabled={busy} onClick={confirmRoleChange}>
                {roleChange.role === 'admin' ? t.usersPage.makeOwner : t.usersPage.makeCashier}
              </Button>
            </>
          }
        >
          <p className="mt-4">
            {(roleChange.role === 'admin' ? t.usersPage.makeOwnerConfirm : t.usersPage.makeCashierConfirm).replace(
              '{name}',
              () => roleChange.target.username,
            )}
          </p>
        </Modal>
      )}

      {resetUser && (
        <Modal title={`${t.usersPage.resetPassword} · ${resetUser.username}`} onClose={() => setResetUser(null)} className="max-w-sm">
          <form noValidate onSubmit={handleReset}>
            <input
              type="password"
              className={`input mt-4 w-full ${resetError !== null ? 'input-error' : ''}`}
              placeholder={t.usersPage.newPassword}
              aria-label={t.usersPage.newPassword}
              value={resetPw}
              required
              minLength={MIN_PASSWORD_CHARACTERS}
              autoFocus
              aria-invalid={resetError !== null}
              aria-describedby={resetError !== null ? 'reset-password-error' : 'reset-password-rule'}
              onChange={(e) => {
                setResetPw(e.target.value);
                setResetError(null);
              }}
            />
            {resetError !== null ? (
              <p id="reset-password-error" role="alert" className="mt-1 text-sm text-error">
                {resetError}
              </p>
            ) : (
              <p id="reset-password-rule" className="mt-1 text-sm opacity-70">{t.auth.passwordRule}</p>
            )}
            <div className="modal-action">
              <button type="button" className="btn" onClick={() => setResetUser(null)}>
                {t.common.cancel}
              </button>
              <Button type="submit" className="btn-primary" loading={busy}>
                {t.common.confirm}
              </Button>
            </div>
          </form>
        </Modal>
      )}
    </div>
  );
}
