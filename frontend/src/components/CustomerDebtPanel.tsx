import { useSyncExternalStore, type ReactNode } from 'react';
import { variantLabel } from '../api/client';
import type { CustomerLedger, DocumentRequest, LedgerEntry } from '../api/contracts';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { paymentReceiptRequest } from '../utils/customerPayment';
import { formatDateTime } from '../utils/dates';
import { formatMoney } from '../utils/format';
import { wireToCents } from '../utils/money';
import type { DebtEditAction } from './DebtEditor';
import { useEmptyText } from './useEmptyText';
import { Async, Badge, Button, EmptyBox, Modal, Panel, Row } from './ui';

const widePanel = '(min-width: 1100px)';
const isWide = () => window.matchMedia(widePanel).matches;

function onWidthChange(listener: () => void) {
  const media = window.matchMedia(widePanel);
  media.addEventListener('change', listener);
  return () => media.removeEventListener('change', listener);
}

type CustomerDebtPanelProps = {
  customer: string;
  accountActions?: React.ReactNode;
  onCorrect?: (kind: 'move' | 'reverse', payment: number, debt: number) => void;
  history: CustomerLedger | undefined;
  loading: boolean;
  error: string | null;
  busy: boolean;
  canWrite: boolean;
  onClose: () => void;
  onReload: () => void;
  onReceive: () => void;
  /** Every payment still in force can print its receipt again: the page prints it and shows any failure. */
  onPrintReceipt: (receipt: DocumentRequest) => void;
  isPrinting: (receipt: DocumentRequest) => boolean;
  onStatement?: () => void;
  statement: ReactNode;
  onEdit?: (action: DebtEditAction) => void;
  editing: boolean;
  notices: ReactNode;
  payment: ReactNode;
};

export default function CustomerDebtPanel({
  customer, accountActions, onCorrect, history, loading, error, busy, canWrite, onClose, onReload, onReceive, onPrintReceipt, isPrinting, onStatement, statement, onEdit, editing, notices, payment,
}: CustomerDebtPanelProps) {
  const { t, lang, currency } = useLanguage();
  const { settings } = useShopSettings();
  const emptyMessage = useEmptyText();
  const wide = useSyncExternalStore(onWidthChange, isWide);
  if (!wide && editing) return null;
  const title = <bdi className="min-w-0 break-words">{customer}</bdi>;
  const close = <Button className="btn-ghost btn-sm" disabled={busy} onClick={onClose}>{t.common.close}</Button>;
  const money = (wire: string) => formatMoney(wire, lang, currency);
  const content = (
    <div className="flex min-w-0 flex-col gap-4">
      {!wide && notices}
      <Async loading={loading && !history} error={error} onRetry={onReload} rows={3}>
        {history && (
          <>
            <Row label={t.tables.balance}>
              <bdi className="text-xl font-bold tabular-nums">{money(history.total_remaining)}</bdi>
            </Row>
            <div className="flex flex-wrap gap-2">
              <Button className="btn-primary btn-sm" disabled={!canWrite || wireToCents(history.total_remaining) <= 0 || !!payment} onClick={onReceive}>
                {t.debts.recordPayment}
              </Button>
              {onStatement && (
                <Button className="btn-outline btn-sm" aria-expanded={!!statement} disabled={busy || history.entries.length === 0} onClick={onStatement}>
                  {t.debts.statement}
                </Button>
              )}
              {onEdit && (
                <Button className="btn-sm" disabled={!canWrite} onClick={() => onEdit({ kind: 'add', customer: history.customer_name, customerId: history.customer_id ?? undefined })}>
                  {t.debts.addDebt}
                </Button>
              )}
              {accountActions && <div className="ms-auto flex flex-wrap gap-2">{accountActions}</div>}
            </div>
            {statement}
            {payment}
            <section className="flex flex-col gap-1">
              <h4 className="font-semibold">{t.debts.creditHistory}</h4>
              {history.debt_count === 0 ? <EmptyBox message={emptyMessage('customerDebts', false)} /> : (
                <ul className="list rounded-box bg-base-100">
                  {history.entries.filter((entry) => entry.kind === 'debt').map((entry) => {
                    const clearedByReturn = entry.status === 'paid' && clearedOnlyByReturn(entry.id, history.entries);
                    return (
                    <li key={entry.id} className="list-row">
                      <div className="list-col-grow">
                        <div className="flex flex-wrap items-start justify-between gap-2">
                          <div className="min-w-0">
                            <p className="font-medium">
                              {entry.order_number === null ? t.debts.manualDebt : (
                                <>{t.debts.saleLink} <bdi className="font-mono">#{entry.order_number}</bdi></>
                              )}
                            </p>
                            <p className="text-xs opacity-70"><bdi dir="ltr">{formatDateTime(entry.occurred_at, settings.timeZone)}</bdi></p>
                          </div>
                          <div className="flex flex-wrap items-center gap-2">
                            <Badge code={clearedByReturn ? 'cleared_by_return' : entry.status}>
                              {clearedByReturn ? t.debts.clearedByReturn : debtStatusLabel(entry.status, t.status)}
                            </Badge>
                            <bdi className="font-semibold tabular-nums">{money(entry.amount)}</bdi>
                          </div>
                        </div>
                        {entry.items.map((item) => (
                          <p key={item.id} className="mt-1 break-words text-sm">
                            <bdi>{variantLabel(item.product_name, item.variant_name)}</bdi> × <bdi>{item.quantity}</bdi>
                          </p>
                        ))}
                        {entry.notes.trim() && <p className="mt-2 break-words text-sm">{entry.notes}</p>}
                        {onEdit && (
                          <div className="mt-2 flex flex-wrap gap-2">
                            <Button className="btn-outline btn-xs" disabled={!canWrite} onClick={() => onEdit({ kind: 'edit', customer: history.customer_name, customerId: history.customer_id ?? undefined, entry })}>
                              {t.common.edit}
                            </Button>
                            <Button className="btn-ghost btn-xs text-error" disabled={!canWrite} onClick={() => onEdit({ kind: 'delete', customer, entry })}>
                              {t.common.delete}
                            </Button>
                          </div>
                        )}
                      </div>
                    </li>
                    );
                  })}
                </ul>
              )}
            </section>
            <section className="flex flex-col gap-1">
              <h4 className="font-semibold">{t.debts.paymentHistory}</h4>
              {history.payment_count === 0 ? <EmptyBox message={emptyMessage('customerPayments', false)} /> : (
                <ul className="list rounded-box bg-base-100">
                  {history.entries.filter((entry) => entry.kind === 'payment').map((entry) => (
                    <li key={entry.id} className="list-row items-center py-2 text-sm">
                      <div className="list-col-grow flex flex-wrap items-center gap-2">
                        <Badge code={entry.method} className="badge-xs">{t.status[entry.method]}</Badge>
                        <bdi dir="ltr" className="text-xs opacity-70">{formatDateTime(entry.occurred_at, settings.timeZone)}</bdi>
                      </div>
                      <bdi className="font-bold whitespace-nowrap tabular-nums">{money(entry.amount)}</bdi>
                      {entry.reversed_at ? <span>{t.accounts.reversed}</span> : (
                        <div className="list-col-wrap col-span-full flex flex-wrap gap-1">
                          {/* Printing is not a write, so it stays on while a payment or a correction is being saved. */}
                          <Button className="btn-ghost btn-xs" loading={isPrinting(paymentReceiptRequest(entry.id))}
                            onClick={() => onPrintReceipt(paymentReceiptRequest(entry.id))}>{t.debts.printReceipt}</Button>
                          {onCorrect && (
                            <>
                              <Button className="btn-ghost btn-xs" disabled={!canWrite}
                                onClick={() => onCorrect('move', entry.id, entry.debt_id)}>{t.accounts.move}</Button>
                              <Button className="btn-ghost btn-xs" disabled={!canWrite}
                                onClick={() => onCorrect('reverse', entry.id, entry.debt_id)}>{t.accounts.reverse}</Button>
                            </>
                          )}
                        </div>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </section>
            {history.return_count > 0 && (
              <section className="flex flex-col gap-1">
                <h4 className="font-semibold">{t.returns.count}</h4>
                <ul className="list rounded-box bg-base-100">
                  {history.entries.filter((entry) => entry.kind === 'return').map((entry) => (
                    <li key={entry.id} className="list-row items-center py-2 text-sm">
                      <div className="list-col-grow flex flex-wrap items-center gap-2">
                        <span className="font-medium">
                          {entry.is_cancel ? t.returns.cancelledSale : t.returns.title} <bdi className="font-mono">#{entry.order_number}</bdi>
                        </span>
                        <bdi dir="ltr" className="text-xs opacity-70">{formatDateTime(entry.occurred_at, settings.timeZone)}</bdi>
                      </div>
                      {/* A return lowers the balance, so the amount reads as a reduction. */}
                      <bdi className="font-bold whitespace-nowrap tabular-nums">{money(`-${entry.amount}`)}</bdi>
                    </li>
                  ))}
                </ul>
              </section>
            )}
          </>
        )}
      </Async>
    </div>
  );

  return wide ? (
    <Panel title={title} actions={close} className="min-w-0">
      {content}
    </Panel>
  ) : (
    <Modal title={<>{title}{close}</>} onClose={onClose} className="max-w-xl">
      <div className="mt-4">{content}</div>
    </Modal>
  );
}

function clearedOnlyByReturn(debtId: number, entries: readonly LedgerEntry[]): boolean {
  const hasReturn = entries.some((item) => item.kind === 'return' && item.debt_id === debtId && !item.is_cancel);
  if (!hasReturn) return false;
  return !entries.some((item) => item.kind === 'payment' && item.debt_id === debtId && !item.reversed_at);
}

function debtStatusLabel(
  status: Extract<LedgerEntry, { kind: 'debt' }>['status'],
  labels: { open: string; settled: string; cancelled: string },
) {
  return labels[status === 'paid' ? 'settled' : status];
}
