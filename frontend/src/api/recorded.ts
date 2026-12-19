// "Save each sale once": the ten commands that carry a client_reference go through here.
// The request is written to storage BEFORE it is sent. If the reply is lost, the request
// stays, and resolve() later asks Rust (operation_lookup) whether it was saved.
import { apiErrorCode, authed, currentRecorderSession } from './client'
import type { CommandInput, CommandOutput, OperationLookup } from './contracts'
import { DesktopInvokeError } from './desktopInvoke'
import { isFileStorage } from './pendingFile'
import {
  createPendingOperations,
  pendingOperationLookupInput,
  type PendingOperation,
  type PendingOperationOwner,
  type PendingOperationStorage,
} from '../utils/pendingOperations'

export type RecordedCommand =
  | 'sale_create'
  | 'sale_return'
  | 'sale_cancel'
  | 'customer_merge'
  | 'debt_payment_move'
  | 'debt_payment_reverse'
  | 'debt_create'
  | 'debt_payment_create'
  | 'customer_payment_create'
  | 'register_open'
  | 'cash_movement_create'

/** What resolve() found for one stored request. */
export type ResolvedOperation =
  | Extract<OperationLookup, { state: 'committed' }>
  | { state: 'absent'; operation: PendingOperation }
  /** Another request was saved under this reference, so this one was not. */
  | { state: 'mismatch'; operation: PendingOperation }
  | { state: 'error'; operation: PendingOperation }

export type Recorder = ReturnType<typeof createRecorder>

type StorageSource = PendingOperationStorage | undefined | (() => PendingOperationStorage | undefined)

// Only a reply that says "not done" lets us forget the request. A lost or unreadable reply
// (or anything we do not understand) may hide a saved sale, so those keep it.
function wasRejected(err: unknown): boolean {
  if (!(err instanceof DesktopInvokeError)) return false
  const { failure } = err
  if (failure.kind === 'invalid_request') return true // never left the app
  return failure.kind === 'backend' && failure.error.code !== 'outcome_unknown'
}

// Refusals that come before Rust looks at the request's reference: the lock, a sign-out, a busy or
// broken store. They say only that this try did nothing. An earlier try with the same reference may
// still have been saved, so a request stored before this try stays stored and is looked up later.
const BEFORE_REFERENCE_CHECK: ReadonlySet<string> = new Set([
  'session_locked', 'unauthenticated', 'stale_session', 'must_change_password', 'forbidden',
  'recovery_required', 'maintenance_in_progress', 'database_busy', 'storage_full', 'storage_error', 'internal',
])

// The person cannot act right now: the till is locked or they are signed out.
const SESSION_REFUSALS: ReadonlySet<string> = new Set(['session_locked', 'unauthenticated', 'stale_session'])

function refusedBeforeReferenceCheck(err: unknown): boolean {
  if (!(err instanceof DesktopInvokeError)) return false
  const { failure } = err
  if (failure.kind === 'invalid_request') return true
  return failure.kind === 'backend' && BEFORE_REFERENCE_CHECK.has(failure.error.code)
}

/** The same reference is in use for other contents: a new request needs a new reference. */
export function referenceConflict(): DesktopInvokeError {
  return new DesktopInvokeError({
    kind: 'backend',
    error: { code: 'reference_conflict', message: 'This reference was already used for a different request.' },
  })
}

export function createRecorder(owner: PendingOperationOwner, storage: StorageSource) {
  const scope = { ...owner }
  const session = currentRecorderSession(scope)
  const isCurrent = () => session !== null && currentRecorderSession(scope) === session

  function assertCurrent(): void {
    if (!isCurrent()) throw new DesktopInvokeError({ kind: 'stale_recorder' })
  }

  let backing: PendingOperationStorage | undefined
  try {
    backing = typeof storage === 'function' ? storage() : storage
  } catch {
    backing = undefined
  }
  const pending = createPendingOperations(scope, () => backing)
  // A file-backed list must reach the disk before a request is sent. Others are written at once.
  const flush = (): Promise<void> => (isFileStorage(backing) ? backing.flush() : Promise.resolve())
  // Forgetting a request can be written later: if it is lost, the next lookup finds the record again.
  const forget = (reference: PendingOperation['input']['client_reference']) => {
    const outcome = pending.removeResolved(reference)
    void flush().catch(() => undefined)
    return outcome
  }
  const holds = (reference: string) =>
    pending.list().some(operation => operation.input.client_reference === reference)
  // Dispatch requires a reference that survived the storage write.
  let durability: 'persisted' | 'memory-only' = pending.loadStatus === 'ready' ? 'persisted' : 'memory-only'
  // Told whenever a request is kept because its outcome is unknown (the pending banner listens).
  const unsettledListeners = new Set<() => void>()

  async function run<Command extends RecordedCommand>(
    command: Command,
    input: CommandInput<Command>,
  ): Promise<CommandOutput<Command>> {
    assertCurrent()
    // Stored before this try: an earlier try may have been saved, so only a real answer forgets it.
    const storedBefore = holds((input as { client_reference: string }).client_reference)
    let retained
    try {
      retained = pending.retain({ command, input } as Parameters<typeof pending.retain>[0])
    } catch {
      throw new DesktopInvokeError({ kind: 'invalid_request' })
    }
    if (retained.status === 'reference-conflict') throw referenceConflict()
    const { operation } = retained
    const reference = operation.input.client_reference
    durability = retained.durability
    let flushError: unknown = null
    if (durability === 'persisted') {
      try {
        await flush()
      } catch (err) {
        flushError = err
        durability = 'memory-only'
      }
    }
    if (durability !== 'persisted') {
      if (!storedBefore) forget(reference)
      // The lock or a sign-out stopped the save: say that, not "could not be saved".
      if (SESSION_REFUSALS.has(apiErrorCode(flushError))) throw flushError
      throw new DesktopInvokeError({
        kind: 'backend',
        error: { code: 'storage_error', message: 'The pending request could not be saved.' },
      })
    }

    assertCurrent()
    const result = await authed(command, operation.input as CommandInput<Command>).catch(err => {
      if (isCurrent()) {
        if (storedBefore && refusedBeforeReferenceCheck(err)) {
          /* kept: it is looked up after unlock or at the next sign-in */
        } else if (wasRejected(err)) forget(reference)
        else for (const listener of [...unsettledListeners]) listener()
      }
      throw err
    })
    assertCurrent()
    forget(reference)
    return result
  }

  /** Asks Rust whether exactly this request was saved, and forgets it only then. */
  async function lookup(operation: PendingOperation): Promise<ResolvedOperation> {
    assertCurrent()
    const reply = await authed('operation_lookup', pendingOperationLookupInput(operation)).catch(() => null)
    assertCurrent()
    if (reply === null) return { state: 'error', operation }
    if (reply.state !== 'committed') return { state: reply.state, operation }
    if (reply.command !== operation.command) return { state: 'mismatch', operation }
    forget(operation.input.client_reference)
    return reply
  }

  return {
    get durability() {
      return durability
    },

    run,

    /** Calls `fn` when a request stays stored because its outcome is unknown. Returns the way to stop listening. */
    onUnsettled(fn: () => void): () => void {
      unsettledListeners.add(fn)
      return () => {
        unsettledListeners.delete(fn)
      }
    },

    lookup,

    /** True while this request is stored, i.e. its outcome is still to be confirmed. */
    holds,

    /** Asks Rust about every stored request. Requests that were saved are removed. */
    async resolve(): Promise<ResolvedOperation[]> {
      assertCurrent()
      const resolved: ResolvedOperation[] = []
      for (const operation of pending.list()) resolved.push(await lookup(operation))
      return resolved
    },

    /** Sends a stored request again, with the same input and the same reference. */
    retrySame(operation: PendingOperation) {
      return run(operation.command, operation.input as CommandInput<typeof operation.command>)
    },

    /** Forgets a stored request. True if it was there. */
    discard(reference: PendingOperation['input']['client_reference']): boolean {
      assertCurrent()
      const outcome = forget(reference)
      return outcome === 'removed' || outcome === 'removed-from-memory'
    },
  }
}
