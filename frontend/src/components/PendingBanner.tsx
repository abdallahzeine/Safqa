import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { api, apiErrorCode, onUnlocked } from '../api/client'
import type { ErrorCode, SaleCreated } from '../api/client'
import type { Recorder, RecordedCommand, ResolvedOperation } from '../api/recorded'
import { useAuth } from '../auth/AuthContext'
import { useCart } from '../cart/CartProvider'
import { useFormat } from '../i18n/useFormat'
import { useLanguage } from '../i18n/useLanguage'
import { formatWire, parseMoney, sumCents } from '../utils/money'
import type { PendingOperation } from '../utils/pendingOperations'
import { useBanner } from './useBanner'
import { Button } from './ui'

/** A request we could not confirm: Rust did not answer, or the check itself failed. */
export type WaitingOperation = Extract<ResolvedOperation, { state: 'absent' | 'mismatch' | 'error' }>

/** A request that turned out to be saved. `order` is the sale's order number, for sales. */
interface SavedNotice {
  id: number
  command: RecordedCommand
  order: number | null
}

export interface PendingValue {
  /** Whether the first lookup after login has finished. */
  ready: boolean
  /** Requests that may not have been saved. While one is a sale, the cashier must not take another payment. */
  waiting: readonly WaitingOperation[]
  /** Asks Rust about every stored request and updates the banner. Returns what it found; the caller handles the saved ones. */
  check: () => Promise<ResolvedOperation[]>
  // Used by the banner itself.
  saved: readonly SavedNotice[]
  /** Why a Retry did not settle things, by the request's reference. */
  problems: Readonly<Record<string, ErrorCode>>
  /** The reference being retried right now. */
  retrying: string | null
  retry: (operation: PendingOperation) => Promise<void>
  discard: (operation: PendingOperation) => void
  dismiss: (id: number) => void
  /** Another person has a request that was never confirmed. */
  others: boolean
  dismissOthers: () => void
}

const PendingContext = createContext<PendingValue | null>(null)

let nextNoticeId = 1

function orderOf(command: RecordedCommand, result: unknown): number | null {
  return command === 'sale_create' ? (result as SaleCreated).sale.order_number : null
}

/**
 * Keeps the list of unconfirmed requests. It asks Rust once after login, and again whenever a
 * screen reports an unknown outcome (`check`). It sits inside the cart provider: a sale that
 * turns out to be saved also empties the cart it was paid from.
 */
export function PendingProvider({ children }: { children: ReactNode }) {
  const { recorder } = useAuth()
  const { formatError } = useFormat()
  const { showError, clearError } = useBanner()
  const { clear, setDraft } = useCart()
  const [waiting, setWaiting] = useState<readonly WaitingOperation[]>([])
  const [saved, setSaved] = useState<readonly SavedNotice[]>([])
  const [problems, setProblems] = useState<Readonly<Record<string, ErrorCode>>>({})
  const [retrying, setRetrying] = useState<string | null>(null)
  const [others, setOthers] = useState(false)
  const [checkedRecorder, setCheckedRecorder] = useState<Recorder | null>(null)

  // What was found. Saved sales empty the cart they were paid from; `announce` also tells the cashier.
  const apply = useCallback(
    (found: ResolvedOperation[], announce: boolean) => {
      setWaiting(found.filter((item): item is WaitingOperation => item.state !== 'committed'))
      const notices: SavedNotice[] = []
      for (const item of found) {
        if (item.state !== 'committed') continue
        if (item.command === 'sale_create' && item.result.sale.client_reference !== null) {
          clear(item.result.sale.client_reference)
        }
        if (announce) notices.push({ id: nextNoticeId++, command: item.command, order: orderOf(item.command, item.result) })
      }
      if (notices.length > 0) setSaved(prev => [...prev, ...notices])
    },
    [clear],
  )

  // Once after login. (React runs effects twice in development; both runs would find the same
  // saved request and announce it twice, so remember which recorder was already asked.)
  const asked = useRef<Recorder | null>(null)
  useEffect(() => {
    if (!recorder || asked.current === recorder) return
    asked.current = recorder
    void recorder.resolve().then(found => {
      apply(found, true)
      setCheckedRecorder(recorder)
    }, () => undefined)
  }, [recorder, apply])

  // Once after sign-in: this provider lasts as long as the sign-in does, through locks and new passwords.
  const askedOthers = useRef(false)
  useEffect(() => {
    if (askedOthers.current) return
    askedOthers.current = true
    void api.pendingOthers().then(setOthers, () => undefined)
  }, [])

  const check = useCallback(async () => {
    if (!recorder) return []
    const found = await recorder.resolve().catch(() => null)
    if (!found) return []
    apply(found, false)
    return found
  }, [recorder, apply])

  // Lookups fail while the till is locked. Once the same person unlocks, look again and say what was saved.
  useEffect(() => onUnlocked(() => {
    if (!recorder) return
    setProblems({})
    void recorder.resolve().then(found => apply(found, true), () => undefined)
  }), [recorder, apply])

  // Any screen's request that ends with an unknown outcome (sale, debt, drawer): look it up, so the banner shows it.
  useEffect(() => recorder?.onUnsettled(() => void check()), [recorder, check])

  // The request is gone for good. The sale it belonged to is no longer "being paid":
  // the next Pay press makes a new reference.
  const forget = useCallback(
    (operation: PendingOperation) => {
      const reference = operation.input.client_reference
      setWaiting(prev => prev.filter(item => item.operation.input.client_reference !== reference))
      if (operation.command === 'sale_create') {
        setDraft(draft => (draft.clientReference === reference ? { ...draft, clientReference: '' } : draft))
      }
    },
    [setDraft],
  )

  const retry = useCallback(
    async (operation: PendingOperation) => {
      if (!recorder) return
      const reference = operation.input.client_reference
      setRetrying(reference)
      clearError()
      try {
        const result = await recorder.retrySame(operation)
        setWaiting(prev => prev.filter(item => item.operation.input.client_reference !== reference))
        setSaved(prev => [
          ...prev,
          { id: nextNoticeId++, command: operation.command, order: orderOf(operation.command, result) },
        ])
        if (operation.command === 'sale_create') clear(reference)
      } catch (err) {
        const code = apiErrorCode(err)
        if (code === 'outcome_unknown' || code === 'invalid_response') {
          // Still not known: the request stays stored and the buttons stay.
          setProblems(prev => ({ ...prev, [reference]: code }))
        } else if (code === 'stale_recorder') {
          showError(formatError(err))
        } else if (recorder.holds(reference)) {
          // Refused before Rust checked it (locked, signed out, busy): still stored, still to be looked up.
          setProblems(prev => ({ ...prev, [reference]: code }))
        } else {
          // Rust said no, and the recorder has forgotten the request.
          forget(operation)
          showError(formatError(err))
        }
      } finally {
        setRetrying(null)
      }
    },
    [recorder, clear, forget, showError, clearError, formatError],
  )

  const discard = useCallback(
    (operation: PendingOperation) => {
      try {
        recorder?.discard(operation.input.client_reference)
        forget(operation)
      } catch (err) {
        showError(formatError(err))
      }
    },
    [recorder, forget, showError, formatError],
  )

  const dismiss = useCallback((id: number) => setSaved(prev => prev.filter(notice => notice.id !== id)), [])
  const dismissOthers = useCallback(() => setOthers(false), [])

  const value = useMemo<PendingValue>(
    () => ({ ready: recorder !== null && checkedRecorder === recorder, waiting, check, saved, problems, retrying, retry, discard, dismiss, others, dismissOthers }),
    [recorder, checkedRecorder, waiting, check, saved, problems, retrying, retry, discard, dismiss, others, dismissOthers],
  )

  return <PendingContext.Provider value={value}>{children}</PendingContext.Provider>
}

// The hook lives here beside its provider, so Fast Refresh warns about the extra export.
// eslint-disable-next-line react-refresh/only-export-components
export function usePending(): PendingValue {
  const ctx = useContext(PendingContext)
  if (!ctx) throw new Error('usePending must be used within PendingProvider')
  return ctx
}

function normalized(typed: string): string | null {
  const cents = parseMoney(typed)
  return cents === null ? null : formatWire(cents)
}

/** The amount a stored request is about, as money text. */
function amountOf(operation: PendingOperation): string | null {
  switch (operation.command) {
    case 'sale_create': {
      // A stored request is never allowed to break the page: anything odd just shows no amount.
      const prices = operation.input.lines.map(line => parseMoney(line.expected_unit_price))
      if (prices.some(price => price === null)) return null
      return formatWire(sumCents(prices.map((price, i) => (price ?? 0) * operation.input.lines[i].quantity)))
    }
    case 'sale_return':
    case 'sale_cancel':
    case 'customer_merge':
    case 'debt_payment_move':
    case 'debt_payment_reverse':
      return null
    case 'debt_create':
      return normalized(operation.input.original_amount)
    case 'debt_payment_create':
    case 'customer_payment_create':
    case 'cash_movement_create':
      return normalized(operation.input.amount)
    case 'register_open':
      return normalized(operation.input.opening_float)
  }
}

/** Shown at the top of every page: records from earlier that were saved, or that need a decision, and whether someone else has one. */
export default function PendingBanner() {
  const { t } = useLanguage()
  const { money } = useFormat()
  const { waiting, saved, problems, retrying, check, retry, discard, dismiss, others, dismissOthers } = usePending()
  const [checking, setChecking] = useState(false)

  if (saved.length === 0 && waiting.length === 0 && !others) return null

  const lookupFailed = waiting.some(item => item.state === 'error')
  const unconfirmed = waiting.filter(item => item.state !== 'error')

  async function tryAgain() {
    setChecking(true)
    try {
      await check()
    } finally {
      setChecking(false)
    }
  }

  return (
    <div className="mb-4 flex flex-col gap-2">
      {saved.map(notice => (
        <div key={notice.id} role="status" className="alert alert-success alert-soft">
          <span>
            {t.pending.saved[notice.command]}
            {notice.order !== null && ` #${notice.order}`}
          </span>
          <button type="button" className="btn btn-sm btn-ghost" onClick={() => dismiss(notice.id)}>
            {t.common.close}
          </button>
        </div>
      ))}

      {lookupFailed && (
        <div role="alert" className="alert alert-warning alert-soft">
          <span>{t.pending.checkFailed}</span>
          <Button className="btn-sm" loading={checking} onClick={() => void tryAgain()}>
            {t.pending.tryAgain}
          </Button>
        </div>
      )}

      {unconfirmed.map(item => {
        const reference = item.operation.input.client_reference
        const amount = amountOf(item.operation)
        const problem = problems[reference] ?? (item.state === 'mismatch' ? 'reference_conflict' : undefined)
        return (
          <div key={reference} role="alert" className="alert alert-warning">
            <div className="flex flex-col">
              <span>
                {t.pending.waiting[item.operation.command]}
                {amount !== null && <b className="ms-2">{money(amount)}</b>}
              </span>
              {item.state === 'absent' && <span className="text-xs">{t.pending.notSaved}</span>}
              {problem !== undefined && <span className="text-xs opacity-70">{t.errors[problem]}</span>}
            </div>
            <div className="flex gap-2">
              <Button className="btn-sm" loading={retrying === reference} onClick={() => void retry(item.operation)}>
                {t.pending.retry}
              </Button>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                disabled={retrying === reference}
                onClick={() => discard(item.operation)}
              >
                {t.pending.discard}
              </button>
            </div>
          </div>
        )
      })}

      {others && (
        <div role="alert" className="alert alert-warning alert-soft">
          <span>{t.pending.others}</span>
          <button type="button" className="btn btn-sm btn-ghost" onClick={dismissOthers}>
            {t.common.close}
          </button>
        </div>
      )}
    </div>
  )
}
