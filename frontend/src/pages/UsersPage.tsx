import { useCallback, useState } from 'react';
import { api, apiErrorMessage, type AuditEntry, type PosUser } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useToast } from '../components/Toast';
import { Async, Badge, Button, EmptyBox, Modal, Panel, TableBox } from '../components/ui';
import { useDebounced, useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';

const AUDIT_ACTIONS = ['create', 'update', 'delete', 'cancel', 'payment', 'refund'];
const AUDIT_ENTITIES = ['sale', 'debt', 'user', 'register_session', 'register_movement'];

export default function UsersPage() {
  const { t } = useLanguage();
  const { isAdmin } = useAuth();
  const { pushError, pushSuccess } = useToast();
  const [form, setForm] = useState({ username: '', password: '', role: 'user' });
  const [resetUser, setResetUser] = useState<PosUser | null>(null);
  const [resetPw, setResetPw] = useState('');
  const [actionFilter, setActionFilter] = useState('');
  const [entityFilter, setEntityFilter] = useState('');
  const [search, setSearch] = useState('');
  const debouncedSearch = useDebounced(search.trim());
  const [busy, setBusy] = useState(false);

  const users = useLoad<PosUser[]>(useCallback(() => api.listPosUsers(), []), []);
  const fetchAudit = useCallback(
    () =>
      api.allAudit({
        action: actionFilter || undefined,
        entity_type: entityFilter || undefined,
        search: debouncedSearch || undefined,
      }),
    [actionFilter, entityFilter, debouncedSearch],
  );
  const audit = useLoad<AuditEntry[]>(fetchAudit, []);

  /** Run a mutation, toast the outcome, refresh the user list. */
  async function run(action: () => Promise<unknown>, fallback: string) {
    setBusy(true);
    try {
      await action();
      pushSuccess(t.messages.changesSaved);
      await Promise.all([users.reload(), audit.reload()]);
      return true;
    } catch (err) {
      pushError(apiErrorMessage(err, fallback));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function handleCreate(e: React.FormEvent) {
    e.preventDefault();
    if (busy) return;
    if (await run(() => api.createPosUser(form), t.messages.saveFailed)) {
      setForm({ username: '', password: '', role: 'user' });
    }
  }

  async function handleReset(e: React.FormEvent) {
    e.preventDefault();
    if (!resetUser || busy) return;
    if (await run(() => api.resetPassword(resetUser.id, resetPw), t.messages.saveFailed)) {
      setResetUser(null);
      setResetPw('');
    }
  }

  if (!isAdmin) return <EmptyBox message={t.messages.forbidden} />;

  return (
    <div className="flex flex-col gap-6">
      <Panel title={t.usersPage.title}>
        <form onSubmit={handleCreate} className="join w-full flex-wrap sm:flex-nowrap">
          <input
            className="input join-item w-full"
            placeholder={t.usersPage.username}
            value={form.username}
            required
            onChange={(e) => setForm({ ...form, username: e.target.value })}
          />
          <input
            type="password"
            className="input join-item w-full"
            placeholder={t.usersPage.password}
            value={form.password}
            required
            minLength={8}
            onChange={(e) => setForm({ ...form, password: e.target.value })}
          />
          <select className="select join-item w-full sm:w-40" value={form.role} onChange={(e) => setForm({ ...form, role: e.target.value })}>
            <option value="user">{t.status.user}</option>
            <option value="admin">{t.status.admin}</option>
          </select>
          <Button type="submit" className="btn-primary join-item" loading={busy}>
            {t.usersPage.addUser}
          </Button>
        </form>
        <Async loading={users.loading} error={users.error} onRetry={() => void users.reload()} rows={3}>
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
                      <Badge code={u.role}>{u.role === 'admin' ? t.status.admin : t.status.user}</Badge>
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
                          onClick={() => void run(() => api.updatePosUser(u.id, { is_active: !u.is_active }), t.messages.forbidden)}
                        >
                          {u.is_active ? t.usersPage.deactivate : t.status.active}
                        </button>
                        <button type="button" className="btn btn-ghost btn-xs" onClick={() => setResetUser(u)}>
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
        <div className="flex flex-wrap gap-2">
          <select className="select select-sm w-auto" value={actionFilter} onChange={(e) => setActionFilter(e.target.value)} aria-label={t.audit.filterAction}>
            <option value="">{t.audit.all}</option>
            {AUDIT_ACTIONS.map((a) => (
              <option key={a} value={a}>{a}</option>
            ))}
          </select>
          <select className="select select-sm w-auto" value={entityFilter} onChange={(e) => setEntityFilter(e.target.value)} aria-label={t.audit.filterEntity}>
            <option value="">{t.audit.all}</option>
            {AUDIT_ENTITIES.map((a) => (
              <option key={a} value={a}>{a}</option>
            ))}
          </select>
          <input type="search" className="input input-sm max-w-xs" placeholder={t.common.search} value={search} onChange={(e) => setSearch(e.target.value)} />
        </div>
        <Async loading={audit.loading} error={audit.error} onRetry={() => void audit.reload()} rows={4}>
          <TableBox>
            <table className="table table-sm">
              <thead>
                <tr>
                  <th>{t.tables.date}</th>
                  <th>{t.tables.user}</th>
                  <th>{t.status.user}</th>
                  <th>{t.audit.filterAction}</th>
                  <th>{t.audit.filterEntity}</th>
                </tr>
              </thead>
              <tbody>
                {audit.data.map((a) => (
                  <tr key={a.id}>
                    <td className="text-xs">{a.occurred_at}</td>
                    <td>{a.username ?? a.user ?? '-'}</td>
                    <td className="text-xs">{a.action} #{a.entity_id ?? '-'}</td>
                    <td>{a.action}</td>
                    <td>{a.entity_type}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </TableBox>
        </Async>
      </Panel>

      {resetUser && (
        <Modal title={`${t.usersPage.resetPassword} · ${resetUser.username}`} onClose={() => setResetUser(null)} className="max-w-sm">
          <form onSubmit={handleReset}>
            <input
              type="password"
              className="input mt-4 w-full"
              placeholder={t.usersPage.newPassword}
              value={resetPw}
              required
              minLength={8}
              autoFocus
              onChange={(e) => setResetPw(e.target.value)}
            />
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
