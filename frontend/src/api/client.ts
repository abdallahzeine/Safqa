// The one place screens talk to the Rust app. Each `api.*` method is one command.
// The session id lives in this module's memory only: a restart needs a new login,
// and a window reload gets it back from `auth_me`.
import type {
  ApiError,
  AppStatus,
  PosUser,
  CommandEnvelope,
  CommandInput,
  CommandName,
  CommandOutput,
  Product,
  Variant,
} from './contracts'
import { desktopInvoke, DesktopInvokeError } from './desktopInvoke'

export type {
  AppStatus,
  AuditEntry,
  AuthSession,
  CustomerLedger,
  Debt,
  DebtPaymentCreated,
  Doc,
  DocLine,
  LedgerEntry,
  PosUser,
  PrinterInfo,
  Product,
  RegisterMovement,
  RegisterSession,
  RegisterSummary,
  Sale,
  SaleCreated,
  SalesPage,
  SalesReport,
  Setting,
  Variant,
} from './contracts'
export type ProductVariant = Variant

/** Every code a screen can get from `apiErrorCode`. */
export type ErrorCode = ApiError['code'] | 'invalid_response' | 'invalid_request' | 'stale_recorder'
export type ErrorMessages = Record<ErrorCode, string>

// ---------------------------------------------------------------- errors

// Unicode isolates (FSI, PDI): keep a name in its own direction inside a sentence of the other language.
const NAME_START = String.fromCharCode(0x2068)
const NAME_END = String.fromCharCode(0x2069)

/** The refusal Rust sent, with its details and fields. Null for anything else (a lost reply, a stale recorder, a plain error). */
export function backendError(err: unknown): ApiError | null {
  return err instanceof DesktopInvokeError && err.failure.kind === 'backend' ? err.failure.error : null
}

/** What went wrong, as one short code. Backend rejections keep the code Rust sent. */
export function apiErrorCode(err: unknown): ErrorCode {
  if (err instanceof DesktopInvokeError) {
    const { failure } = err
    return failure.kind === 'backend' ? failure.error.code : failure.kind
  }
  return 'internal'
}

/**
 * The message to show for an error, in the user's language. Known refusals name the
 * amount, the name or the wait Rust sent. `money` writes an amount the screen's way; without it
 * the plain amount (for example "5.00") is shown.
 */
export function errorMessage(
  err: unknown,
  t: { errors: ErrorMessages; durations: { seconds: (n: number) => string } },
  money: (wire: string) => string = (wire) => wire,
): string {
  const error = backendError(err)
  if (error !== null) {
    switch (error.code) {
      case 'cash_short':
        return fillText(t.errors.cash_short, { short_by: money(error.details.short_by) })
      case 'duplicate_name':
        return fillText(t.errors.duplicate_name, { name: `${NAME_START}${error.details.name}${NAME_END}` })
      case 'name_too_long':
        return fillText(t.errors.name_too_long, { max: String(error.details.max) })
      case 'credit_limit':
        return fillText(t.errors.credit_limit, {
          limit: money(error.details.limit),
          balance: money(error.details.balance),
        })
      case 'too_many_attempts':
        return fillText(t.errors.too_many_attempts, { seconds: t.durations.seconds(error.details.retry_after_seconds) })
    }
  }
  return t.errors[apiErrorCode(err)] ?? t.errors.internal
}

function fillText(template: string, fields: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) => fields[key] ?? match)
}

/** How long Rust asked to wait before the next recovery try, or null for any other error. */
export function retryAfterSeconds(err: unknown): number | null {
  const error = backendError(err)
  return error?.code === 'too_many_attempts' ? error.details.retry_after_seconds : null
}

/** Audit `details` is JSON text from Rust. Returns the object, or null if it is not one. */
export function parseAuditDetails(text: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(text)
    if (typeof value !== 'object' || value === null || Array.isArray(value)) return null
    return value as Record<string, unknown>
  } catch {
    return null
  }
}

// ---------------------------------------------------------------- session

let session: string | null = null
let sessionUserId: PosUser['id'] | null = null
let datasetEpoch: AppStatus['dataset_epoch'] = null
const signedOutListeners = new Set<() => void>()
const lockedListeners = new Set<() => void>()
const unlockedListeners = new Set<() => void>()

export function setSession(id: string, userId: PosUser['id'] | null = null): void {
  session = id
  sessionUserId = userId
}

export function clearSession(): void {
  session = null
  sessionUserId = null
}

export function currentRecorderSession(owner: {
  user_id: PosUser['id']
  dataset_epoch: AppStatus['dataset_epoch']
}): string | null {
  return owner.user_id === sessionUserId && owner.dataset_epoch === datasetEpoch ? session : null
}

function observeDataset(status: AppStatus): AppStatus {
  datasetEpoch = status.dataset_epoch
  return status
}

export function currentSession(): string | null {
  return session
}

/** Calls `fn` when the app says the session is gone. Returns the way to stop listening. */
export function onSignedOut(fn: () => void): () => void {
  signedOutListeners.add(fn)
  return () => {
    signedOutListeners.delete(fn)
  }
}

/** Calls `fn` when Rust says the session is locked (idle too long). Returns the way to stop listening. */
export function onLocked(fn: () => void): () => void {
  lockedListeners.add(fn)
  return () => {
    lockedListeners.delete(fn)
  }
}

/** Calls `fn` after the same person unlocks the till. Returns the way to stop listening. */
export function onUnlocked(fn: () => void): () => void {
  unlockedListeners.add(fn)
  return () => {
    unlockedListeners.delete(fn)
  }
}

// A reply for the session we used says it is dead: forget it and tell the listeners, once.
// Later replies for the same session (a page loading three lists) find it already gone.
// A locked session stays: only its own password, or signing out, ends the lock.
function noticeSignedOut(usedSession: string, err: unknown): void {
  const code = apiErrorCode(err)
  if (session !== usedSession) return
  if (code === 'session_locked') {
    for (const fn of [...lockedListeners]) fn()
    return
  }
  if (code !== 'unauthenticated' && code !== 'stale_session') return
  clearSession()
  for (const fn of [...signedOutListeners]) fn()
}

// ---------------------------------------------------------------- calling commands

// The generic name and the envelope cannot be tied together by the compiler here, so this
// one call is loose. desktopInvoke still checks the envelope and the reply with zod.
const invokeLoose = desktopInvoke as unknown as (name: CommandName, envelope: unknown) => Promise<unknown>

// The commands whose envelope carries the session: `{ request: { session_id, input } }`.
type AuthedName = {
  [Name in CommandName]: CommandEnvelope<Name> extends { request: unknown } ? Name : never
}[CommandName]

type DualModeName = 'daily_copies_list' | 'failure_log_list' | 'restore_prepare' | 'restore_apply' | 'candidate_discard'

/** A command that needs a signed-in user. With no session it fails without calling Rust. */
export async function authed<Name extends AuthedName>(
  name: Name,
  input: CommandInput<Name>,
): Promise<CommandOutput<Name>> {
  const sessionId = session
  if (sessionId === null) {
    throw new DesktopInvokeError({
      kind: 'backend',
      error: { code: 'unauthenticated', message: 'Sign in to continue.' },
    })
  }
  try {
    return (await invokeLoose(name, { request: { session_id: sessionId, input } })) as CommandOutput<Name>
  } catch (err) {
    noticeSignedOut(sessionId, err)
    throw err
  }
}

// Restore and discard work with or without a session (the shop may be in recovery):
// the session id, when there is one, goes inside the input.
async function dualMode<Name extends DualModeName>(
  name: Name,
  input: Omit<CommandInput<Name>, 'session_id'>,
): Promise<CommandOutput<Name>> {
  const sessionId = session
  try {
    const withSession = sessionId === null ? input : { ...input, session_id: sessionId }
    return (await invokeLoose(name, { input: withSession })) as CommandOutput<Name>
  } catch (err) {
    if (sessionId !== null) noticeSignedOut(sessionId, err)
    throw err
  }
}

// ---------------------------------------------------------------- the api

// Sales, returns, cancellations and other writes with operation references go
// through the recorder (recorded.ts).
export const api = {
  // Start-up and maintenance (no session needed)
  appStatus: () => desktopInvoke('app_status', { input: {} }).then(observeDataset),
  setupCreate: (input: CommandInput<'setup_create'>) =>
    desktopInvoke('setup_create', { input }).then((created) => {
      observeDataset(created)
      return created
    }),
  recoveryRetry: () => desktopInvoke('recovery_retry', { input: {} }).then(observeDataset),
  importPrepare: (input: CommandInput<'import_prepare'> = {}) => desktopInvoke('import_prepare', { input }),
  importApply: (input: CommandInput<'import_apply'>) => desktopInvoke('import_apply', { input }).then(observeDataset),
  dailyCopiesList: () => dualMode('daily_copies_list', {}),
  failureLogList: (limit?: number) => dualMode('failure_log_list', limit === undefined ? {} : { limit }),
  restorePrepare: (input: Omit<CommandInput<'restore_prepare'>, 'session_id'> = {}) =>
    dualMode('restore_prepare', input),
  restoreApply: (input: Omit<CommandInput<'restore_apply'>, 'session_id'>) =>
    dualMode('restore_apply', input).then(observeDataset),
  candidateDiscard: (candidateId: string) => dualMode('candidate_discard', { candidate_id: candidateId }),
  backupCreate: () => authed('backup_create', {}),
  backupLocationGet: () => authed('backup_location_get', {}),
  backupLocationSet: (input: CommandInput<'backup_location_set'> = {}) => authed('backup_location_set', input),
  backupStatus: () => authed('backup_status', {}),

  // Signing in
  login: (username: string, password: string) => desktopInvoke('auth_login', { input: { username, password } }),
  me: () => desktopInvoke('auth_me', { input: {} }),
  logout: () => authed('auth_logout', {}),
  changePassword: (current: string, newPassword: string) =>
    authed('auth_change_password', { current, new_password: newPassword }),
  resetPassword: (userId: number, newPassword: string) =>
    authed('auth_reset_password', { user_id: userId, new_password: newPassword }),

  // The idle lock and the owner recovery code
  activity: () => authed('auth_activity', {}),
  lock: () => authed('auth_lock', {}),
  unlock: async (password: string) => {
    const session = await authed('auth_unlock', { password })
    for (const fn of [...unlockedListeners]) fn()
    return session
  },
  recover: (recoveryCode: string, newPassword: string) =>
    desktopInvoke('auth_recover', { input: { recovery_code: recoveryCode, new_password: newPassword } }),
  recoveryCodeGet: () => authed('recovery_code_get', {}),
  recoveryCodeCreate: (password: string) => authed('recovery_code_create', { password }),

  // Staff and the activity log
  listPosUsers: () => authed('users_list', {}),
  createPosUser: (data: CommandInput<'user_create'>) => authed('user_create', data),
  updatePosUser: (id: number, data: { role?: 'admin' | 'user'; is_active?: boolean }) =>
    authed('user_update', { id, ...data }),
  // One page of the activity log, newest first.
  auditPage: (params: CommandInput<'audit_list'> = {}) => authed('audit_list', params),

  // Products
  allProducts: (params: CommandInput<'products_list'> = {}) => authed('products_list', params),
  allVariants: (params: CommandInput<'variants_list'> = {}) => authed('variants_list', params),
  productSave: (input: CommandInput<'product_save'>) => authed('product_save', input),
  productSetActive: (id: number, isActive: boolean) =>
    authed('product_set_active', { id, is_active: isActive }),
  deleteProduct: (id: number, force = false) => authed('product_delete', { id, force }),
  variantDelete: (id: number, force = false) => authed('variant_delete', { id, force }),

  // Shop settings
  getSettings: () => authed('settings_get', {}),
  saveSettings: (values: CommandInput<'settings_save'>['values']) => authed('settings_save', { values }),

  // Sales (creating one goes through the recorder). One page; the first also has the summary, for the owner only.
  salesPage: (params: CommandInput<'sales_list'> = {}) => authed('sales_list', params),

  // Debts and customer payments (creating them goes through the recorder). Both lists are read a page at a time.
  debtsPage: (params: CommandInput<'debts_list'> = {}) => authed('debts_list', params),
  paymentsHistory: (input: CommandInput<'payments_history'> = {}) => authed('payments_history', input),
  getDebt: (id: number) => authed('debt_get', { id }),
  updateDebt: (id: number, data: Omit<CommandInput<'debt_update'>, 'id'>) =>
    authed('debt_update', { id, ...data }),
  deleteDebt: (id: number) => authed('debt_delete', { id }),
  getOutstanding: () => authed('debts_outstanding', {}),
  getCustomerHistory: (customer: number | string) =>
    authed('customer_ledger', typeof customer === 'number' ? { customer_id: customer } : { customer }),
  customers: () => authed('customers_list', {}),
  createCustomer: (input: CommandInput<'customer_create'>) => authed('customer_create', input),
  updateCustomer: (input: CommandInput<'customer_update'>) => authed('customer_update', input),

  // Cash drawer (opening it and cash in/out go through the recorder)
  getCurrentRegister: (input: CommandInput<'register_current'> = {}) => authed('register_current', input),
  allRegisterSessions: () => authed('register_sessions', {}),
  allRegisterMovements: (sessionId?: number) =>
    authed('register_movements', sessionId === undefined ? {} : { session: sessionId }),
  closeRegister: (id: number, countedTotal: string, note?: string) =>
    authed('register_close', note ? { id, counted_total: countedTotal, note } : { id, counted_total: countedTotal }),
  fixRegisterCount: (id: number, countedTotal: string, reason: string) =>
    authed('register_count_fix', { id, counted_total: countedTotal, reason }),

  // Reports
  getSalesReport: (input: CommandInput<'sales_report'> = {}) => authed('sales_report', input),

  // Documents (receipt, close-out, statement, report), built by Rust: the preview returns the
  // document with the paper drawn from it
  getDocumentImage: (input: CommandInput<'document_image'>) => authed('document_image', input),

  // Paper: the printers on this PC (owner only), and one document sent to the shop's printer
  printersList: () => authed('printers_list', {}),
  printDocument: (input: CommandInput<'print_document'>) => authed('print_document', input),

  // Whether someone else on this shop's data has a request that was never confirmed
  pendingOthers: () => authed('pending_operations_others', {}),

  // Used by the recorder to ask whether a request was saved
  operationLookup: (command: CommandInput<'operation_lookup'>['command'], request: { client_reference: string }) =>
    authed('operation_lookup', { client_reference: request.client_reference, command, request }),
}

// ---------------------------------------------------------------- small helpers

/** Display label for a sellable line: "Tea (Large)" or plain "Tea". */
export function variantLabel(productName: string, variantName?: string | null): string {
  const v = (variantName ?? '').trim()
  return v ? `${productName} (${v})` : productName
}

/** The sizes of a product that can be sold now, in the order Rust sent them. */
export function activeVariants(product: Product): Variant[] {
  return product.variants.filter(v => v.is_active)
}
