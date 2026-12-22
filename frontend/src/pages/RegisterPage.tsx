import { useCallback, useId, useMemo, useRef, useState } from 'react';
import { api, apiErrorCode, type RegisterMovement, type RegisterSession, type RegisterSummary } from '../api/client';
import type { CommandInput, DocumentRequest } from '../api/contracts';
import { runWithRecovery } from '../api/runWithRecovery';
import { useAuth } from '../auth/AuthContext';
import { Banner } from '../components/Banner';
import { DocumentPreview } from '../components/DocView';
import OpenDrawerForm from '../components/OpenDrawerForm';
import PrintWarning from '../components/PrintWarning';
import { useBanner } from '../components/useBanner';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { useEmptyText } from '../components/useEmptyText';
import { useToast } from '../components/useToast';
import { Async, Badge, Button, EmptyBox, Field, Modal, PageHeader, Panel, Stat, Stats, TableBox } from '../components/ui';
import { useLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { canSaveCountFix } from '../utils/countFix';
import { formatDateTime } from '../utils/dates';
import { countCheck, movementReason } from '../utils/drawer';
import { movementMissing } from '../utils/missingInput';
import { formatWire, parseMoney, wireToCents } from '../utils/money';

type Tone = 'up' | 'down' | 'flat';
type MovementKind = 'cash_in' | 'cash_out';

interface RegisterData {
  session: RegisterSession | null;
  /** The open drawer's running cash. Rust sends it to the owner only; a cashier counts blind. */
  summary: RegisterSummary | null;
  last_counted_total: string | null;
  history: RegisterSession[];
}

function closeoutRequest(id: RegisterSession['id']) {
  return { kind: 'closeout', id } satisfies DocumentRequest;
}

function toneOfCents(cents: number): Tone {
  return cents > 0 ? 'up' : cents < 0 ? 'down' : 'flat';
}

function diffTone(difference: string | null): Tone {
  return difference === null ? 'flat' : toneOfCents(wireToCents(difference));
}

const TONE_CLASS: Record<Tone, string> = { up: 'text-success', down: 'text-error', flat: '' };

/** A person's user name, or a dash when nobody is recorded (old data, a removed user). */
function whoText(username: string | null): string {
  return username ?? '—';
}

export default function RegisterPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, lang } = useLanguage();
  const { money, moneyCents, formatError } = useFormat();
  const { settings } = useShopSettings();
  const { recorder, isAdmin } = useAuth();
  const { showError, clearError } = useBanner();
  const { notify } = useToast();
  const printing = useDocumentPrint();
  const printWarning = <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} />;
  const emptyMessage = useEmptyText();
  const toneLabel: Record<Tone, string> = { up: t.register.surplus, down: t.register.shortage, flat: t.register.balanced };
  const orDash = (v: string | null) => (v !== null ? money(v) : '—');

  // The owner asks for the drawer with its running cash; a cashier asks blind (and Rust answers a
  // cashier blind whatever is asked). Every reload asks again, so the figures are the latest.
  const fetchRegister = useCallback(async (): Promise<RegisterData> => {
    const [current, history] = await Promise.all([api.getCurrentRegister({ blind: !isAdmin }), api.allRegisterSessions()]);
    return { ...current, history };
  }, [isAdmin]);
  const { data, loading, error, reload } = useLoad<RegisterData>(fetchRegister, { session: null, summary: null, last_counted_total: null, history: [] });
  const { session, summary, last_counted_total, history } = data;
  const lastSession = history[0] ?? null;

  // Movements of the picked session; defaults to the current (or last) one.
  // Depends on data, so every register refresh also refreshes movements.
  const [pickedId, setPickedId] = useState<number | null>(null);
  const movementsId = pickedId ?? session?.id ?? lastSession?.id ?? null;
  const fetchMovements = useCallback(() => {
    const id = pickedId ?? data.session?.id ?? data.history[0]?.id ?? null;
    // The movements are the owner's: Rust refuses a cashier, so their page never asks.
    return !isAdmin || id === null ? Promise.resolve([]) : api.allRegisterMovements(id);
  }, [pickedId, data, isAdmin]);
  const movements = useLoad<RegisterMovement[]>(fetchMovements, []);

  const [movKind, setMovKind] = useState<MovementKind | null>(null);
  const [movAmount, setMovAmount] = useState('');
  const [movReason, setMovReason] = useState('');
  const [closeDialog, setCloseDialog] = useState(false);
  const [counted, setCounted] = useState('');
  const [closeNote, setCloseNote] = useState('');
  const [closed, setClosed] = useState<ReturnType<typeof closeoutRequest> | null>(null);
  const [closedDifference, setClosedDifference] = useState<string | null>(null);
  // What the drawer should hold, asked for as the count window opens. A cashier counts blind: never set for them.
  const [expectedAtClose, setExpectedAtClose] = useState<string | null>(null);
  const [fixSession, setFixSession] = useState<RegisterSession | null>(null);
  const [fixAmount, setFixAmount] = useState('');
  const [fixReason, setFixReason] = useState('');
  const [busy, setBusy] = useState(false);
  // Set as soon as Enter or a click starts a save: `busy` is read too late to stop a second one.
  const saving = useRef(false);
  const movementFormId = useId();
  const fixFormId = useId();
  // True while we ask Rust whether a request with a lost reply was saved.
  const [checking, setChecking] = useState(false);
  // Why Rust refused, said inside the dialog that is open (a banner on the page would sit behind it).
  const [dialogError, setDialogError] = useState<string | null>(null);

  const [receiptSessionId, setReceiptSessionId] = useState<RegisterSession['id'] | null>(null);
  const closeout = useMemo(() => {
    const id = receiptSessionId ?? data.history.find((entry) => entry.status === 'closed')?.id;
    return id === undefined ? null : closeoutRequest(id);
  }, [receiptSessionId, data]);

  // Typed text → cents. A movement must be above zero.
  const movCents = parseMoney(movAmount);
  const movMissing = movementMissing(movAmount, movReason);
  // `null` until a valid count is typed; Close stays disabled until then.
  const count = countCheck(counted, expectedAtClose);
  const countedCents = count.kind === 'ok' ? count.cents : null;
  const countDifference = count.kind === 'ok' ? count.difference : null;
  const fixCents = parseMoney(fixAmount);
  const fixCanSave = canSaveCountFix(fixAmount, fixReason);

  /**
   * Sends a recorded cash in/out once (the reference is made now, when the button is pressed)
   * and refreshes: the new row in the list is the confirmation (a cashier has no list and gets a
   * message). True when it was saved or the lookup found it saved.
   * (Opening the drawer lives in OpenDrawerForm, shared with the selling screen.)
   */
  async function send<Command extends 'cash_movement_create'>(
    command: Command,
    input: CommandInput<Command>,
  ): Promise<boolean> {
    if (busy || !recorder) return false;
    setBusy(true);
    setDialogError(null);
    clearError();
    try {
      const outcome = await runWithRecovery(recorder, command, input, () => setChecking(true));
      // A lost reply that Rust never saw stays stored for the pending banner. Say so and move on.
      if (outcome.state === 'pending' || outcome.state === 'conflict') showError(formatError(outcome.error));
      // The owner sees the new row in the list; a cashier has no list, so say it.
      else if (!isAdmin) notify(t.register.cashInDone);
      await reload();
      return true;
    } catch (err) {
      setDialogError(formatError(err));
      // The drawer is not in the state the screen showed: refresh so it shows the real one.
      const code = apiErrorCode(err);
      if (code === 'register_already_open' || code === 'register_closed') await reload();
      return false;
    } finally {
      setBusy(false);
      setChecking(false);
    }
  }

  // The shared open-drawer form saved (or looked up) the opening: show the drawer as it is now.
  async function handleOpened() {
    setPickedId(null);
    setReceiptSessionId(null);
    await reload();
  }

  function openMovementDialog(kind: MovementKind) {
    setMovKind(kind);
    setMovAmount('');
    setMovReason('');
    setDialogError(null);
  }

  async function handleMovement() {
    if (!movKind || !session || movCents === null || movMissing !== null || saving.current) return;
    const input = {
      client_reference: crypto.randomUUID(),
      session: session.id,
      kind: movKind,
      amount: formatWire(movCents),
      reason: movReason.trim(),
    };
    saving.current = true;
    try {
      if (await send('cash_movement_create', input)) setMovKind(null);
    } finally {
      saving.current = false;
    }
  }

  async function openCloseDialog() {
    // The count always starts empty: the cashier counts the cash, the app never fills it in.
    setCounted('');
    setCloseNote('');
    setDialogError(null);
    setExpectedAtClose(null);
    setCloseDialog(true);
    if (!isAdmin) return;
    try {
      const current = await api.getCurrentRegister({ blind: false });
      setExpectedAtClose(current.summary?.expected ?? null);
    } catch {
      // The count can still be saved; there is just no difference to show before it.
    }
  }

  async function handleClose() {
    if (!session || countedCents === null || busy) return;
    setBusy(true);
    setDialogError(null);
    clearError();
    try {
      const reply = await api.closeRegister(session.id, formatWire(countedCents), closeNote.trim() || undefined);
      // The close-out summary that opens next is the confirmation.
      setCloseDialog(false);
      setClosed(closeoutRequest(reply.session.id));
      setClosedDifference(reply.summary.difference);
      setReceiptSessionId(null);
      await reload();
    } catch (err) {
      if (apiErrorCode(err) === 'register_closed') {
        // It was closed already: the dialog goes, so the message goes on the page, which shows the real state.
        setCloseDialog(false);
        showError(formatError(err));
        await reload();
      } else {
        setDialogError(formatError(err));
      }
    } finally {
      setBusy(false);
    }
  }

  function openFixDialog(target: RegisterSession) {
    setFixSession(target);
    setFixAmount('');
    setFixReason('');
    setDialogError(null);
  }

  async function handleFixCount() {
    if (!fixSession || !fixCanSave || fixCents === null || busy || saving.current) return;
    saving.current = true;
    setBusy(true);
    setDialogError(null);
    clearError();
    try {
      await api.fixRegisterCount(fixSession.id, formatWire(fixCents), fixReason.trim());
      setFixSession(null);
      await reload();
      notify(t.register.fixCountDone);
    } catch (err) {
      setDialogError(formatError(err));
    } finally {
      saving.current = false;
      setBusy(false);
    }
  }

  function movementKindLabel(kind: RegisterMovement['kind']): string {
    if (kind === 'cash_in') return t.register.cashIn;
    if (kind === 'cash_out') return t.register.cashOut;
    if (kind === 'sale') return t.payments.kindSale;
    return t.payments.kindDebtPayment;
  }

  const isOpen = session?.status === 'open';

  return (
    <div className="flex flex-col gap-6">
      {!closed && printWarning}
      <PageHeader
        title={t.register.title}
        desc={t.pageDescription.register}
        actions={
          isOpen && (
            <>
              <button type="button" className="btn btn-outline btn-sm" onClick={() => openMovementDialog('cash_in')}>
                {t.register.cashIn}
              </button>
              {/* Only the owner takes cash out: a cashier could log a cash out to hide a shortage. */}
              {isAdmin && (
                <button type="button" className="btn btn-outline btn-sm" onClick={() => openMovementDialog('cash_out')}>
                  {t.register.cashOut}
                </button>
              )}
              <button type="button" className="btn btn-error btn-sm" onClick={() => void openCloseDialog()}>
                {t.register.closeRegister}
              </button>
            </>
          )
        }
      />

      <Async loading={loading} error={error} onRetry={() => void reload()} rows={6}>
        {!session ? (
          <>
            {lastSession && (
              <Panel title={<span>{t.register.lastSession} <bdi dir="ltr">#{lastSession.id}</bdi></span>}>
                <div className="flex flex-wrap gap-x-6 gap-y-1 text-sm">
                  <span className="opacity-70">
                    {t.register.openedAt}: <bdi dir="ltr">{formatDateTime(lastSession.opened_at, settings.timeZone)}</bdi>
                  </span>
                  <span className="opacity-70">
                    {t.register.openedBy}: {whoText(lastSession.opened_by_username)}
                  </span>
                  {lastSession.closed_at !== null && (
                    <span className="opacity-70">
                      {t.register.closedAt}: <bdi dir="ltr">{formatDateTime(lastSession.closed_at, settings.timeZone)}</bdi>
                    </span>
                  )}
                  {lastSession.closed_at !== null && (
                    <span className="opacity-70">
                      {t.register.closedBy}: {whoText(lastSession.closed_by_username)}
                    </span>
                  )}
                </div>
                <Stats>
                  <Stat title={t.register.opening} value={money(lastSession.opening_float)} />
                  {lastSession.opening_difference !== null && (
                    <Stat
                      title={t.register.openingDifference}
                      value={money(lastSession.opening_difference)}
                      tone={TONE_CLASS[diffTone(lastSession.opening_difference)]}
                    />
                  )}
                  {lastSession.expected_total !== null && (
                    <Stat title={t.register.expected} value={money(lastSession.expected_total)} />
                  )}
                  {lastSession.closing_count !== null && (
                    <Stat title={t.register.counted} value={money(lastSession.closing_count)} />
                  )}
                  {lastSession.difference !== null && (
                    <Stat
                      title={t.register.difference}
                      value={money(lastSession.difference)}
                      tone={TONE_CLASS[diffTone(lastSession.difference)]}
                      desc={toneLabel[diffTone(lastSession.difference)]}
                    />
                  )}
                </Stats>
              </Panel>
            )}
            <Panel title={t.register.openRegister}>
              <p className="text-sm opacity-70">{t.register.noOpenSession}</p>
              <OpenDrawerForm lastCounted={last_counted_total} onChanged={handleOpened} />
            </Panel>
          </>
        ) : (
          <Panel
            title={<span>{t.register.currentSession} <bdi dir="ltr">#{session.id}</bdi></span>}
            actions={
              <div className="flex flex-wrap items-center gap-2">
                <Badge code="open">{t.status.open}</Badge>
                {/* The owner's mid-shift check: the close-out page of the drawer that is still open. */}
                {isAdmin && (
                  <Button className="btn-sm" loading={printing.isPrinting(closeoutRequest(session.id))} disabled={busy}
                    onClick={() => void printing.print(closeoutRequest(session.id))}>
                    {t.register.printOpenReport}
                  </Button>
                )}
              </div>
            }
          >
            <p className="text-xs opacity-70">
              {t.register.openedAt}: <bdi dir="ltr">{formatDateTime(session.opened_at, settings.timeZone)}</bdi> · {t.register.openedBy}: {whoText(session.opened_by_username)}
            </p>
            {/* What the drawer should hold now and what that is made of: Rust's own figures, owner only. */}
            {isAdmin && summary && (
              <Stats>
                <Stat title={t.register.expectedNow} value={money(summary.expected)} />
              </Stats>
            )}
            <Stats>
              <Stat title={t.register.opening} value={money(session.opening_float)} />
              {session.opening_difference !== null && (
                <Stat title={t.register.openingDifference} value={money(session.opening_difference)}
                  tone={TONE_CLASS[diffTone(session.opening_difference)]} />
              )}
            </Stats>
            {isAdmin && summary && (
              <Stats>
                <Stat title={t.register.salesCash} value={money(summary.sales_cash_total)} />
                <Stat title={t.register.debtCash} value={money(summary.debt_cash_total)} />
                <Stat title={t.register.cashIn} value={money(summary.cash_in_total)} />
                <Stat title={t.register.cashOut} value={money(summary.cash_out_total)} desc={t.register.cashOutNote} />
              </Stats>
            )}
          </Panel>
        )}

        {isAdmin && (
        <Panel
          title={
            movementsId !== null
              ? <span>{t.register.movements} — <bdi dir="ltr">#{movementsId}</bdi></span>
              : t.register.movements
          }
        >
            <Async
              loading={movements.loading}
              error={movements.error}
              onRetry={() => void movements.reload()}
              empty={movements.data.length === 0}
              emptyText={emptyMessage('registerMovements', false)}
              rows={3}
            >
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
                        <td className="text-xs"><bdi dir="ltr">{formatDateTime(m.occurred_at, settings.timeZone)}</bdi></td>
                        <td>
                          <Badge code={m.kind}>{movementKindLabel(m.kind)}</Badge>
                        </td>
                        <td className="font-bold">{money(m.amount)}</td>
                        {/* "#20" is isolated left-to-right, or the Arabic words before it draw it as "20#". */}
                        <td className="text-xs">{movementReason(m, lang).replace(/#\d+/g, '⁦$&⁩') || '—'}</td>
                        {/* The receipt number, not the sale's row number: the two differ after a restore. */}
                        <td className="font-mono text-xs">{m.order_number !== null ? <bdi dir="ltr">#{m.order_number}</bdi> : '—'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </TableBox>
            </Async>
        </Panel>
        )}

        {closeout && (
          <Panel
            title={<span>{t.register.receiptTitle} — <bdi dir="ltr">#{closeout.id}</bdi></span>}
            actions={
              <Button className="btn-sm" loading={printing.isPrinting(closeout)} disabled={busy} onClick={() => void printing.print(closeout)}>
                {t.register.printClose}
              </Button>
            }
          >
            <DocumentPreview input={closeout} />
          </Panel>
        )}

        {isAdmin && (
        <Panel title={t.register.history}>
          {history.length === 0 ? (
            <EmptyBox message={emptyMessage('registerSessions', false)} />
          ) : (
            <TableBox>
              <table className="table table-sm table-zebra">
                <thead>
                  <tr>
                    <th>{t.register.session}</th>
                    <th>{t.register.openedAt}</th>
                    <th>{t.register.closedAt}</th>
                    <th>{t.register.opening}</th>
                    <th>{t.register.openingDifference}</th>
                    <th>{t.register.expected}</th>
                    <th>{t.register.counted}</th>
                    <th>{t.register.difference}</th>
                    <th>{t.tables.actions}</th>
                  </tr>
                </thead>
                <tbody>
                  {history.map((s) => {
                    const tone = diffTone(s.difference);
                    const input = closeoutRequest(s.id);
                    return (
                      <tr key={s.id} className={s.id === movementsId ? 'bg-base-200' : ''}>
                        <td className="font-mono">#{s.id}</td>
                        <td className="text-xs">
                          <bdi dir="ltr" className="whitespace-nowrap">{formatDateTime(s.opened_at, settings.timeZone)}</bdi>
                          <div className="opacity-70">
                            {t.register.openedBy}: {whoText(s.opened_by_username)}
                          </div>
                        </td>
                        <td className="text-xs">
                          {s.closed_at ? <bdi dir="ltr" className="whitespace-nowrap">{formatDateTime(s.closed_at, settings.timeZone)}</bdi> : '—'}
                          {s.closed_at && (
                            <div className="opacity-70">
                              {t.register.closedBy}: {whoText(s.closed_by_username)}
                            </div>
                          )}
                        </td>
                        <td className="whitespace-nowrap tabular-nums">{money(s.opening_float)}</td>
                        <td className="whitespace-nowrap tabular-nums">{orDash(s.opening_difference)}</td>
                        <td className="whitespace-nowrap tabular-nums">{orDash(s.expected_total)}</td>
                        <td className="whitespace-nowrap tabular-nums">{orDash(s.closing_count)}</td>
                        <td className={`whitespace-nowrap font-bold tabular-nums ${TONE_CLASS[tone]}`}>
                          {s.difference !== null ? (
                            <>
                              {money(s.difference)}
                              <span className="block text-xs font-normal">{toneLabel[tone]}</span>
                            </>
                          ) : '—'}
                        </td>
                        <td>
                          <div className="flex flex-wrap gap-1">
                            <button type="button" className="btn btn-ghost btn-xs whitespace-nowrap" onClick={() => setPickedId(s.id)}>
                              {t.common.view}
                            </button>
                            {s.status === 'closed' && (
                              <>
                                <Button className="btn-ghost btn-xs whitespace-nowrap" loading={printing.isPrinting(input)} disabled={busy} onClick={() => {
                                  setReceiptSessionId(s.id);
                                  void printing.print(input);
                                }}>
                                  {t.common.print}
                                </Button>
                                <button type="button" className="btn btn-ghost btn-xs whitespace-nowrap" disabled={busy} onClick={() => openFixDialog(s)}>
                                  {t.register.fixCount}
                                </button>
                              </>
                            )}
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
        )}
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
              <Button type="submit" form={movementFormId} className="btn-primary btn-sm" loading={busy} disabled={movMissing !== null || !recorder}>
                {t.common.confirm}
              </Button>
            </>
          }
        >
          <form id={movementFormId} noValidate onSubmit={(e) => { e.preventDefault(); void handleMovement(); }}>
            <Field label={t.forms.amount}>
              <input
                type="text"
                inputMode="decimal"
                className={`input w-full ${movMissing?.invalid ? 'input-error' : ''}`}
                value={movAmount}
                autoFocus
                onChange={(e) => setMovAmount(e.target.value)}
              />
            </Field>
            <Field label={t.register.reason}>
              <input
                type="text"
                className="input w-full"
                value={movReason}
                onChange={(e) => setMovReason(e.target.value)}
              />
            </Field>
          </form>
          {checking && <p className="text-xs opacity-70">{t.register.checking}</p>}
          {dialogError !== null && (
            <Banner kind="error" onClose={() => setDialogError(null)}>
              {dialogError}
            </Banner>
          )}
          <p className="min-h-7 text-sm" aria-live="polite">
            {movMissing && (
              <span className={movMissing.invalid ? 'text-error' : 'opacity-70'}>
                {movMissing.invalid
                  ? t.debts.invalidAmount
                  : movMissing.field === 'amount' ? t.register.missingAmount : t.register.missingReason}
              </span>
            )}
          </p>
        </Modal>
      )}

      {closeDialog && isOpen && session && (
        <Modal
          title={<span>{t.register.closeRegister} <bdi dir="ltr">#{session.id}</bdi></span>}
          onClose={() => setCloseDialog(false)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setCloseDialog(false)}>
                {t.common.cancel}
              </button>
              <Button className="btn-error btn-sm" loading={busy} disabled={countedCents === null} onClick={() => void handleClose()}>
                {t.register.confirmClose}
              </Button>
            </>
          }
        >
          <Field label={t.register.countedTotal}>
            <input
              type="text"
              inputMode="decimal"
              className={`input w-full ${countedCents === null && counted.trim() !== '' ? 'input-error' : ''}`}
              value={counted}
              autoFocus
              onChange={(e) => setCounted(e.target.value)}
            />
          </Field>
          {/* One fixed-height line, so the dialog does not jump as the cashier types. */}
          <p className="min-h-7 text-sm" aria-live="polite">
            {count.kind === 'empty' && <span className="opacity-70">{t.register.countedHint}</span>}
            {count.kind === 'invalid' && <span className="text-error">{t.register.invalidAmount}</span>}
            {countDifference === 0 && <span>{t.register.closeSame}</span>}
            {countDifference !== null && countDifference !== 0 && (
              <span className={TONE_CLASS[toneOfCents(countDifference)]}>
                {countDifference < 0 ? t.register.closeShort : t.register.closeOver} <bdi>{moneyCents(Math.abs(countDifference))}</bdi>
              </span>
            )}
          </p>
          <Field label={t.register.closeNote}>
            <input type="text" className="input w-full" value={closeNote} onChange={(e) => setCloseNote(e.target.value)} />
          </Field>
          {dialogError !== null && (
            <Banner kind="error" onClose={() => setDialogError(null)}>
              {dialogError}
            </Banner>
          )}
        </Modal>
      )}

      {fixSession && (
        <Modal
          title={t.register.fixCountTitle.replace('#{id}', () => `\u2066#${fixSession.id}\u2069`)}
          onClose={() => { if (!busy) setFixSession(null); }}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => setFixSession(null)}>
                {t.common.cancel}
              </button>
              <Button type="submit" form={fixFormId} className="btn-primary btn-sm" loading={busy} disabled={!fixCanSave}>
                {t.common.save}
              </Button>
            </>
          }
        >
          <p className="text-sm">
            {t.register.fixCountNow}: <b>{orDash(fixSession.closing_count)}</b>
          </p>
          <form id={fixFormId} noValidate onSubmit={(e) => { e.preventDefault(); void handleFixCount(); }}>
            <Field
              label={t.register.fixCountNew}
              hint={fixAmount.trim() !== '' && fixCents === null && <span className="text-error">{t.register.invalidAmount}</span>}
            >
              <input
                type="text"
                inputMode="decimal"
                className={`input w-full ${fixAmount.trim() !== '' && fixCents === null ? 'input-error' : ''}`}
                value={fixAmount}
                autoFocus
                onChange={(e) => setFixAmount(e.target.value)}
              />
            </Field>
            <Field label={t.register.fixCountReason}>
              <input
                type="text"
                className="input w-full"
                value={fixReason}
                onChange={(e) => setFixReason(e.target.value)}
              />
            </Field>
          </form>
          <p className="text-xs opacity-70">{t.register.fixCountHint}</p>
          {dialogError !== null && (
            <Banner kind="error" onClose={() => setDialogError(null)}>
              {dialogError}
            </Banner>
          )}
          {/* An amount typed wrongly is said under its box; this line is only for the reason. */}
          <p className="min-h-7 text-sm" aria-live="polite">
            {fixCents !== null && !fixCanSave && <span className="opacity-70">{t.register.missingReason}</span>}
          </p>
        </Modal>
      )}

      {closed && (
        <Modal
          title={<span>{t.register.closeSuccess} <bdi dir="ltr">#{closed.id}</bdi></span>}
          onClose={() => setClosed(null)}
          className="max-w-sm"
          actions={
            <>
              <button type="button" className="btn btn-sm" onClick={() => setClosed(null)}>
                {t.common.close}
              </button>
              <Button className="btn-primary btn-sm" loading={printing.isPrinting(closed)} onClick={() => void printing.print(closed)}>
                {t.register.printClose}
              </Button>
            </>
          }
        >
          <div className="mt-3 flex flex-col gap-3">
            {/* The paper below has the figures; this says in words what they mean. */}
            {closedDifference !== null && (
              <p className={`text-lg font-bold ${TONE_CLASS[diffTone(closedDifference)]}`}>
                {t.register.difference}: <bdi>{money(closedDifference)}</bdi> ({toneLabel[diffTone(closedDifference)]})
              </p>
            )}
            {printing.failure?.input.id === closed.id && printWarning}
            <DocumentPreview input={closed} />
          </div>
        </Modal>
      )}
    </div>
  );
}
