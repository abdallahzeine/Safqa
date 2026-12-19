import { z } from 'zod'
import { appStatusSchema, commandSchemas, idSchema } from '../api/contracts'
import type { AppStatus, CommandInput, Id } from '../api/contracts'

export type PendingOperationOwner = Readonly<{
  dataset_epoch: Extract<AppStatus, { state: 'ready' }>['dataset_epoch']
  user_id: Id
}>

const ownerSchema = z.strictObject({
  // The Ready option owns the dataset epoch validator and brand.
  dataset_epoch: appStatusSchema.options[1].shape.dataset_epoch,
  user_id: idSchema,
}) satisfies z.ZodType<PendingOperationOwner>

const operationSchema = z.discriminatedUnion('command', [
  z.strictObject({ command: z.literal('sale_create'), input: commandSchemas.sale_create.input }),
  z.strictObject({ command: z.literal('sale_return'), input: commandSchemas.sale_return.input }),
  z.strictObject({ command: z.literal('customer_merge'), input: commandSchemas.customer_merge.input }),
  z.strictObject({ command: z.literal('debt_payment_move'), input: commandSchemas.debt_payment_move.input }),
  z.strictObject({ command: z.literal('debt_payment_reverse'), input: commandSchemas.debt_payment_reverse.input }),
  z.strictObject({ command: z.literal('sale_cancel'), input: commandSchemas.sale_cancel.input }),
  z.strictObject({ command: z.literal('debt_create'), input: commandSchemas.debt_create.input }),
  z.strictObject({ command: z.literal('debt_payment_create'), input: commandSchemas.debt_payment_create.input }),
  z.strictObject({ command: z.literal('customer_payment_create'), input: commandSchemas.customer_payment_create.input }),
  z.strictObject({ command: z.literal('register_open'), input: commandSchemas.register_open.input }),
  z.strictObject({ command: z.literal('cash_movement_create'), input: commandSchemas.cash_movement_create.input }),
])

const storedOperationsSchema = z.strictObject({
  owner: ownerSchema,
  operations: operationSchema.array().refine(operations =>
    new Set(operations.map(operation => operation.input.client_reference)).size === operations.length),
})

type JsonPrimitive = string | number | boolean | null | undefined
type Immutable<T> = T extends JsonPrimitive ? T : { readonly [Key in keyof T]: Immutable<T[Key]> }

type ParsedOperation = z.output<typeof operationSchema>
export type PendingOperation = Immutable<ParsedOperation>
export type PendingOperationRequest = z.input<typeof operationSchema>
export type PendingOperationStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>

type Reference = PendingOperation['input']['client_reference']

function freezeJson(value: unknown): void {
  if (typeof value === 'object' && value !== null) {
    for (const child of Object.values(value)) freezeJson(child)
    Object.freeze(value)
  }
}

function freezeOperation(operation: ParsedOperation): PendingOperation {
  freezeJson(operation)
  return operation
}

export function pendingOperationLookupInput(operation: PendingOperation) {
  return Object.freeze({
    client_reference: operation.input.client_reference,
    command: operation.command,
    request: operation.input,
  } satisfies CommandInput<'operation_lookup'>)
}

type LoadResult =
  | { status: 'ready'; storage: PendingOperationStorage; raw: string | null; operations: ParsedOperation[] }
  | { status: 'unavailable' | 'invalid' }

function loadOperations(
  owner: PendingOperationOwner,
  key: string,
  getStorage: () => PendingOperationStorage | undefined,
): LoadResult {
  let storage: PendingOperationStorage | undefined
  let raw: string | null
  try {
    storage = getStorage()
    if (!storage) return { status: 'unavailable' }
    raw = storage.getItem(key)
  } catch {
    return { status: 'unavailable' }
  }

  if (raw === null) return { status: 'ready', storage, raw, operations: [] }

  try {
    const payload: unknown = JSON.parse(raw)
    const saved = storedOperationsSchema.parse(payload)
    if (saved.owner.dataset_epoch === owner.dataset_epoch && saved.owner.user_id === owner.user_id) {
      return { status: 'ready', storage, raw, operations: saved.operations }
    }
  } catch {
    return { status: 'invalid' }
  }
  return { status: 'invalid' }
}

type RetainResult =
  | { status: 'retained'; operation: PendingOperation; durability: 'persisted' | 'memory-only' }
  | { status: 'reference-conflict'; existing: PendingOperation }

type RemovalResult = 'removed' | 'removed-from-memory' | 'persist-failed' | 'missing'

/** Where this person's list lived in WebView storage (still the key inside the saved list's storage). */
export function pendingOperationsKey(owner: PendingOperationOwner): string {
  return `safqa.pending.v2:${owner.dataset_epoch}:${owner.user_id}`
}

export function createPendingOperations(
  scope: PendingOperationOwner,
  getStorage: () => PendingOperationStorage | undefined,
) {
  const owner = ownerSchema.parse(scope)
  const key = pendingOperationsKey(owner)
  const loaded = loadOperations(owner, key, getStorage)
  const operations = new Map<Reference, PendingOperation>()
  if (loaded.status === 'ready') {
    for (const operation of loaded.operations) {
      operations.set(operation.input.client_reference, freezeOperation(operation))
    }
  }
  let lastStored = loaded.status === 'ready' ? loaded.raw : null
  let persistedReferences = new Set(operations.keys())

  function persist(next: PendingOperation[], retainedReference?: Reference): boolean {
    if (loaded.status !== 'ready') return false
    const { storage } = loaded
    try {
      // Preserve the backing value if another handle changed it after this one loaded.
      if (storage.getItem(key) !== lastStored) return false
      if (retainedReference !== undefined && persistedReferences.has(retainedReference)) return true
      const raw = next.length === 0 ? null : JSON.stringify({ owner, operations: next })
      if (raw === null) storage.removeItem(key)
      else storage.setItem(key, raw)
      lastStored = raw
      persistedReferences = new Set(next.map(operation => operation.input.client_reference))
      return true
    } catch {
      return false
    }
  }

  return {
    loadStatus: loaded.status,
    list: (): readonly PendingOperation[] => Object.freeze([...operations.values()]),
    retain(request: PendingOperationRequest | PendingOperation): RetainResult {
      const operation = freezeOperation(operationSchema.parse(request))
      const reference = operation.input.client_reference
      const existing = operations.get(reference)
      if (existing && JSON.stringify(existing) !== JSON.stringify(operation)) {
        return { status: 'reference-conflict', existing }
      }

      const retained = existing ?? operation
      operations.set(reference, retained)
      const persisted = persist([...operations.values()], reference)
      return { status: 'retained', operation: retained, durability: persisted ? 'persisted' : 'memory-only' }
    },
    removeResolved(reference: Reference): RemovalResult {
      if (!operations.has(reference)) return 'missing'
      if (!persistedReferences.has(reference)) {
        operations.delete(reference)
        return 'removed-from-memory'
      }

      const remaining = [...operations.values()].filter(operation => operation.input.client_reference !== reference)
      if (!persist(remaining)) return 'persist-failed'
      operations.delete(reference)
      return 'removed'
    },
  }
}
