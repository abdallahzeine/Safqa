import { useCallback, useState } from 'react';
import { api, apiErrorMessage, type RegisterMovement, type RegisterSession } from '../api/client';
import { useToast } from '../components/Toast';
import { Async, Badge, Button, EmptyBox, Field, LoadingBlock, Modal, PageHeader, Panel, Stat, Stats, TableBox } from '../components/ui';
import { useLoad } from '../hooks';
import { useLanguage } from '../i18n/useLanguage';
import { formatDateTime, formatMoney } from '../utils/format';
import { printAfterPaint } from '../utils/print';
import { isNonNegativeAmount, isPositiveAmount, parseAmount, remaining, toMoneyString } from '../utils/saleMath';

type Tone = 'up' | 'down' | 'flat';
type MovementKind = 'cash_in' | 'cash_out';

function diffTone(difference: string | number | null | undefined): Tone {
  const d = typeof difference === 'number' ? difference : (parseAmount(difference) ?? 0);
  if (d > 0.004) return 'up';
  if (d < -0.004) return 'down';
  return 'flat';
}

const TONE_CLASS: Record<Tone, string> = { up: 'text-success', down: 'text-error', flat: '' };

export default function RegisterPage() {
  const { t, lang, currency } = useLanguage();
  const { pushError, pushSuccess } = useToast();
  const money = (v: string | number) => formatMoney(v, lang, currency);
  const toneLabel: Record<Tone, string> = { up: t.register.surplus, down: t.register.shortage, flat: t.register.balanced };
  const orDash = (v: string | null) => (v !== null ? money(v) : '—');

  const fetchRegister = useCallback(async () => {
    const [current, history] = await Promise.all([api.getCurrentRegister(), api.allRegisterSessions()]);
    return { ...current, history };
  }, []);
  const { data, loading, error, reload } = useLoad(fetchRegister, { session: null, summary: null, history: [] as RegisterSession[] });
  const { session, summary, history } = data;
  const lastSession = history[0] ?? null;

  // Movements of the picked session; defaults to the current (or last) one.
  // Depends on data, so every register refresh also refreshes movements.
  const [pickedId, setPickedId] = useState<number | null>(null);
  const movementsId = pickedId ?? session?.id ?? lastSession?.id ?? null;
  const fetchMovements = useCallback(() => {
    const id = pickedId ?? data.session?.id ?? data.history[0]?.id ?? null;
    return id === null ? Promise.resolve([]) : api.allRegisterMovements(id);
  }, [pickedId, data]);
  const movements = useLoad<RegisterMovement[]>(fetchMovements, []);

  const [openFloat, setOpenFloat] = useState('0.00');
  const [openNote, setOpenNote] = useState('');
  const [movKind, setMovKind] = useState<MovementKind | null>(null);
  const [movAmount, setMovAmount] = useState('');
  const [movReason, setMovReason] = useState('');
  const [closeDialog, setCloseDialog] = useState(false);
  const [counted, setCounted] = useState('');
  const [closeNote, setCloseNote] = useState('');
  const [busy, setBusy] = useState(false);

  const [receiptText, setReceiptText] = useState<string | null>(null);
  const [receiptSessionId, setReceiptSessionId] = useState<number | null>(null);

  /** Run a register mutation once, toast the result, refresh everything. */
  async function run(action: () => Promise<unknown>, success: string) {
    if (busy) return false;
    setBusy(true);
    try {
      await action();
      pushSuccess(success);
      await reload();
      return true;
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function handleOpen() {
    const trimmed = openFloat.trim();
    if (!isNonNegativeAmount(trimmed)) {
      pushError(t.register.invalidAmount);
      return;
    }
    setPickedId(null);
    if (await run(() => api.openRegister(toMoneyString(parseAmount(trimmed) ?? 0), openNote.trim() || undefined), t.register.openSuccess)) {
      setOpenNote('');
    }
  }

  function openMovementDialog(kind: MovementKind) {
    setMovKind(kind);
    setMovAmount('');
    setMovReason('');
  }

  async function handleMovement() {
    if (!movKind) return;
    const amount = movAmount.trim();
    if (!isPositiveAmount(amount)) {
      pushError(t.register.invalidAmount);
      return;
    }
    if (!movReason.trim()) {
      pushError(t.register.reasonRequired);
      return;
    }
    const ok = await run(
      () => api.createCashMovement(movKind, toMoneyString(parseAmount(amount) ?? 0), movReason.trim(), session?.id),
      t.register.movementRecorded,
    );
    if (ok) setMovKind(null);
  }

  function openCloseDialog() {
    setCounted(summary ? summary.expected : '');
    setCloseNote('');
    setCloseDialog(true);
  }

  const expectedNum = parseAmount(summary?.expected) ?? 0;
  const countedNum = parseAmount(counted.trim());
  const closeDiff = countedNum === null ? null : remaining(countedNum, expectedNum);

  async function handleClose() {
    if (!session) return;
    const trimmed = counted.trim();
    if (!isNonNegativeAmount(trimmed)) {
      pushError(t.register.invalidAmount);
      return;
    }
    const ok = await run(
      () => api.closeRegister(session.id, toMoneyString(parseAmount(trimmed) ?? 0), closeNote.trim() || undefined),
      t.register.closeSuccess,
    );
    if (ok) setCloseDialog(false);
  }

  async function handlePrintClose(id: number) {
    setBusy(true);
    try {
      const result = await api.getRegisterReceipt(id);
      setReceiptText(result.receipt);
      setReceiptSessionId(id);
      printAfterPaint();
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
    } finally {
      setBusy(false);
    }
  }

  function movementKindLabel(kind: string): string {
    if (kind === 'cash_in') return t.register.cashIn;
    if (kind === 'cash_out') return t.register.cashOut;
    return kind;
  }

  const zSessionId = session?.id ?? lastSession?.id ?? null;
  const isOpen = session?.status === 'open';

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title={t.register.title}
        desc={t.pageDescription.register}
        actions={
          isOpen && (
            <>
              <button type="button" className="btn btn-outline btn-sm" onClick={() => openMovementDialog('cash_in')}>
                {t.register.cashIn}
              </button>
              <button type="button" className="btn btn-outline btn-sm" onClick={() => openMovementDialog('cash_out')}>
                {t.register.cashOut}
              </button>
              <button type="button" className="btn btn-error btn-sm" onClick={openCloseDialog}>
                {t.register.closeRegister}
              </button>
            </>
          )
        }
      />

      <Async loading={loading} error={error} onRetry={() => void reload()} rows={6}>
        {!session ? (
          <Panel title={t.register.openRegister}>
            <p className="text-sm opacity-70">{t.register.noOpenSession}</p>
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <Field label={t.register.openingFloat}>
                <input type="number" min="0" step="0.01" className="input w-full" value={openFloat} onChange={(e) => setOpenFloat(e.target.value)} />
              </Field>
              <Field label={t.register.openNote}>
                <input type="text" className="input w-full" value={openNote} onChange={(e) => setOpenNote(e.target.value)} />
              </Field>
            </div>
            <div className="card-actions justify-end">
              <Button className="btn-primary btn-sm" loading={busy} onClick={() => void handleOpen()}>
                {t.common.open}
              </Button>
            </div>
            {lastSession && (
              <div className="rounded-box border border-base-300 bg-base-100 p-4">
                <h3 className="text-sm font-bold">
                  {t.register.lastSession} #{lastSession.id}
                </h3>
                <div className="flex flex-wrap gap-x-6 gap-y-1 pt-2 text-sm">
                  <span className="opacity-70">
                    {t.register.openedAt}: {formatDateTime(lastSession.opened_at, lang)}
                  </span>
                  <span>
                    {t.register.opening}: <b>{money(lastSession.opening_float)}</b>
                  </span>
                  {lastSession.expected_total !== null && (
                    <span>
                      {t.register.expected}: <b>{money(lastSession.expected_total)}</b>
                    </span>
                  )}
                  {lastSession.closing_count !== null && (
                    <span>
                      {t.register.counted}: <b>{money(lastSession.closing_count)}</b>
                    </span>
                  )}
                  {lastSession.difference !== null && (
                    <span className={`font-bold ${TONE_CLASS[diffTone(lastSession.difference)]}`}>
                      {t.register.difference}: {money(lastSession.difference)}
                    </span>
                  )}
                </div>
              </div>
            )}
          </Panel>
        ) : (
          <Panel
            title={`${t.register.currentSession} #${session.id}`}
            actions={<Badge code="open">{t.status.open}</Badge>}
          >
            <p className="text-xs opacity-70">
              {t.register.openedAt}: {formatDateTime(session.opened_at, lang)}
            </p>
            {summary && (
              <>
                <Stats>
                  <Stat title={t.register.opening} value={money(summary.opening)} />
                  <Stat
                    title={t.register.salesCash}
                    value={money(summary.sales_cash_total)}
                    desc={t.historyPage.itemsCount.replace('{count}', `${summary.sales_cash_count}`)}
                    tone="text-primary"
                  />
                  <Stat
                    title={t.register.debtCash}
                    value={money(summary.debt_cash_total)}
                    desc={t.historyPage.itemsCount.replace('{count}', `${summary.debt_cash_count}`)}
                    tone="text-secondary"
                  />
                </Stats>
                <Stats>
                  <Stat title={t.register.cashIn} value={money(summary.cash_in_total)} tone="text-success" />
                  <Stat title={t.register.cashOut} value={money(summary.cash_out_total)} tone="text-error" />
                  <Stat title={t.register.expectedTotal} value={money(summary.expected)} />
                </Stats>
              </>
            )}
          </Panel>
        )}

        {zSessionId !== null && (
          <Panel
            title={`${t.register.receiptTitle} — #${receiptSessionId ?? zSessionId}`}
            actions={
              <Button className="btn-sm" loading={busy} onClick={() => void handlePrintClose(zSessionId)}>
                {t.register.printClose}
              </Button>
            }
          >
            {receiptText !== null && (
              <div className="hidden print:block">
                <pre dir="ltr" className="print-area w-fit font-mono text-xs leading-relaxed whitespace-pre-wrap">
                  {receiptText}
                </pre>
              </div>
            )}
          </Panel>
        )}

        <Panel title={`${t.register.movements}${movementsId !== null ? ` — #${movementsId}` : ''}`}>
          {movements.loading ? (
            <LoadingBlock rows={3} />
          ) : movements.data.length === 0 ? (
            <EmptyBox message={t.register.emptyMovements} />
          ) : (
            <TableBox>
              <table className="table table-zebra">
                <thead>
                  <tr>
                    <th>{t.tables.date}</th>
                    <th>{t.register.kind}</th>
                    <th>{t.tables.amount}</th>
                    <th>{t.register.reason}</th>
                    <th>{t.payments.related}</th>
                  </tr>
                </thead>
                <tbody>
                  {movements.data.map((m) => (
                    <tr key={m.id}>
                      <td className="text-xs">{formatDateTime(m.occurred_at, lang)}</td>
                      <td>
                        <Badge code={m.kind}>{movementKindLabel(m.kind)}</Badge>
                      </td>
                      <td className="font-bold">{money(m.amount)}</td>
                      <td className="text-xs">{m.reason || '—'}</td>
                      <td className="font-mono text-xs">{m.sale !== null ? `#${m.sale}` : '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </TableBox>
          )}
        </Panel>

        <Panel title={t.register.history}>
          {history.length === 0 ? (
            <EmptyBox message={t.register.emptyHistory} />
          ) : (
            <TableBox>
              <table className="table table-zebra">
                <thead>
                  <tr>
                    <th>{t.register.session}</th>
                    <th>{t.register.openedAt}</th>
                    <th>{t.register.closedAt}</th>
                    <th>{t.register.opening}</th>
                    <th>{t.register.expected}</th>
                    <th>{t.register.counted}</th>
                    <th>{t.register.difference}</th>
                    <th>{t.tables.actions}</th>
                  </tr>
                </thead>
                <tbody>
                  {history.map((s) => {
                    const tone = diffTone(s.difference);
                    return (
                      <tr key={s.id} className={s.id === movementsId ? 'bg-base-200' : ''}>
                        <td className="font-mono">#{s.id}</td>
                        <td className="text-xs">{formatDateTime(s.opened_at, lang)}</td>
                        <td className="text-xs">{s.closed_at ? formatDateTime(s.closed_at, lang) : '—'}</td>
                        <td>{money(s.opening_float)}</td>
                        <td>{orDash(s.expected_total)}</td>
                        <td>{orDash(s.closing_count)}</td>
                        <td className={`font-bold ${TONE_CLASS[tone]}`}>
                          {s.difference !== null ? `${money(s.difference)} (${toneLabel[tone]})` : '—'}
                        </td>
                        <td>
                          <div className="flex gap-1">
                            <button type="button" className="btn btn-ghost btn-xs" onClick={() => setPickedId(s.id)}>
                              {t.common.view}
                            </button>
                            <button type="button" className="btn btn-ghost btn-xs" disabled={busy} onClick={() => void handlePrintClose(s.id)}>
                              {t.common.print}
                            </button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </TableBox>
          )}
        </Panel>
      </Async>

      {movKind && (
        <Modal
          title={movKind === 'cash_in' ? t.register.cashIn : t.register.cashOut}
          onClose={() => setMovKind(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setMovKind(null)}>
                {t.common.cancel}
              </button>
              <Button className="btn-primary btn-sm" loading={busy} onClick={() => void handleMovement()}>
                {t.common.confirm}
              </Button>
            </>
          }
        >
          <Field label={t.forms.amount}>
            <input type="number" min="0" step="0.01" className="input w-full" value={movAmount} autoFocus onChange={(e) => setMovAmount(e.target.value)} />
          </Field>
          <Field label={t.register.reason}>
            <input type="text" className="input w-full" value={movReason} onChange={(e) => setMovReason(e.target.value)} />
          </Field>
        </Modal>
      )}

      {closeDialog && isOpen && session && (
        <Modal
          title={`${t.register.closeRegister} #${session.id}`}
          onClose={() => setCloseDialog(false)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setCloseDialog(false)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error btn-sm" loading={busy} onClick={() => void handleClose()}>
                {t.register.confirmClose}
              </Button>
            </>
          }
        >
          <p className="py-2 text-sm opacity-70">{t.register.countedHint}</p>
          <p className="text-sm">
            {t.register.expectedTotal}: <b>{money(expectedNum)}</b>
          </p>
          <Field
            label={t.register.countedTotal}
            hint={
              closeDiff !== null && (
                <span className={`font-bold ${TONE_CLASS[diffTone(closeDiff)]}`}>
                  {t.register.difference}: {money(closeDiff)} ({toneLabel[diffTone(closeDiff)]})
                </span>
              )
            }
          >
            <input type="number" min="0" step="0.01" className="input w-full" value={counted} onChange={(e) => setCounted(e.target.value)} />
          </Field>
          <Field label={t.register.closeNote}>
            <input type="text" className="input w-full" value={closeNote} onChange={(e) => setCloseNote(e.target.value)} />
          </Field>
        </Modal>
      )}
    </div>
  );
}
