import { z } from 'zod'

const text = z.string()
const flag = z.boolean()
const empty = z.strictObject({})
const unitResult = z.null()
const count = z.int().nonnegative()
const uint32 = z.uint32()

export const idSchema = z.int().positive().brand<'Id'>()
const orderNumber = z.int().positive().brand<'OrderNumber'>()
const byId = z.strictObject({ id: idSchema })
const uuidV4 = z.uuidv4()
const sessionId = uuidV4.brand<'SessionId'>()
const candidateId = uuidV4.brand<'CandidateId'>()
// Rust's database validation checks the UUID version and canonical spelling.
const datasetEpoch = z.string()
  .regex(/^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[\da-f]{4}-[\da-f]{12}$/)
  .brand<'DatasetEpoch'>()
const newReference = uuidV4.refine(value => value === value.toLowerCase()).brand<'ClientReference'>()

// A stored amount can contain at most 10 significant whole digits. Aggregates
// have a wider range. Balances and net report figures can be signed.
export const moneyInputSchema = z.string()
  .regex(/^0*\d{1,10}(?:\.\d{1,2})?$/)
  .brand<'MoneyInput'>()
const positiveMoneyInput = moneyInputSchema.refine(value => /[1-9]/.test(value))
export const wireMoneySchema = z.string().regex(/^(?:0|[1-9]\d*)\.\d{2}$/).brand<'WireMoney'>()
const storedMoney = wireMoneySchema.max(13)
export const signedMoneySchema = z.string()
  .regex(/^-?(?:0|[1-9]\d*)\.\d{2}$/)
  .refine(value => value !== '-0.00')
  .brand<'SignedMoney'>()
export const utcMicrosSchema = z.iso.datetime({ precision: 6 }).brand<'UtcMicros'>()

// Every paged command takes `limit` and `offset` and replies with the rows of one page and where
// the next page starts (`null` on the last). Rust checks the same bounds.
const paging = {
  limit: z.int().min(1).max(200).optional(),
  offset: uint32.optional(),
}
export function page<Row extends z.ZodType>(row: Row) {
  return z.strictObject({ rows: row.array(), next_offset: uint32.nullable() })
}
export type Page<Row> = { rows: Row[]; next_offset: number | null }

const method = z.enum(['cash', 'card', 'other'])
const role = z.enum(['admin', 'user'])
const saleStatus = z.enum(['paid', 'partial', 'debt'])
const debtStatus = z.enum(['open', 'paid', 'cancelled'])
const cashKind = z.enum(['cash_in', 'cash_out'])
const movementKind = cashKind.or(z.enum(['sale', 'debt_payment']))
const language = z.enum(['ar', 'en'])
const quantity = z.int().min(1).max(100_000)
const nullableId = idSchema.nullable()
const nullableText = text.nullable()
const nullableCashAttachment = flag.nullable()

const recoveryReason = z.enum([
  'missing_database', 'corrupt_database', 'newer_schema', 'migration_failed',
  'replacement_interrupted', 'storage_error',
])

const readyStatus = z.strictObject({
  state: z.literal('ready'),
  schema_version: uint32,
  dataset_epoch: datasetEpoch,
  reason: z.null(),
})
export const appStatusSchema = z.discriminatedUnion('state', [
  z.strictObject({
    state: z.literal('first_run'),
    schema_version: z.null(),
    dataset_epoch: z.null(),
    reason: z.literal('missing_database'),
  }),
  readyStatus,
  z.strictObject({
    state: z.literal('recovery'),
    schema_version: uint32.nullable(),
    dataset_epoch: z.null(),
    reason: recoveryReason,
  }),
])

const posUser = z.strictObject({
  id: idSchema,
  username: text,
  role,
  is_active: flag,
  must_change_password: flag,
  is_admin: flag,
})
const authSession = z.strictObject({ session_id: sessionId, user: posUser, locked: flag })
// Four groups of four Crockford base-32 characters, e.g. "7K3M-0QX9-B2RT-H8VW".
export const recoveryCodeSchema = text.regex(/^[0-9A-HJKMNP-TV-Z]{4}(?:-[0-9A-HJKMNP-TV-Z]{4}){3}$/)
const recovered = z.strictObject({ username: text, recovery_code: recoveryCodeSchema })
const recoveryCodeStatus = z.strictObject({ created_at: utcMicrosSchema.nullable(), username: nullableText, works: flag })
const recoveryCodeCreated = z.strictObject({
  recovery_code: recoveryCodeSchema,
  created_at: utcMicrosSchema,
  username: text,
})
const passwordReset = z.strictObject({ user: posUser, reauthenticate: flag })

const variant = z.strictObject({
  id: idSchema,
  product: idSchema,
  name: text,
  price: storedMoney,
  is_active: flag,
  sort_order: uint32,
})
const product = z.strictObject({
  id: idSchema,
  name: text,
  category: text,
  price: storedMoney,
  is_active: flag,
  created_at: utcMicrosSchema,
  updated_at: utcMicrosSchema,
  variants: variant.array(),
})
const deleteResult = byId.extend({ deleted: flag, deactivated: flag })
const setting = z.strictObject({ key: text, value: text, updated_at: utcMicrosSchema })
const auditDetails = text.refine(value => {
  try {
    // Check syntax while retaining the original number tokens and keys.
    JSON.parse(value)
    return true
  } catch {
    return false
  }
}, 'Invalid audit details JSON').brand<'AuditDetailsJson'>()
const auditEntry = z.strictObject({
  id: idSchema,
  user: nullableId,
  username: nullableText,
  action: text,
  entity_type: text,
  entity_id: count.nullable(),
  entity_label: nullableText,
  occurred_at: utcMicrosSchema,
  details: auditDetails,
})

const saleItem = z.strictObject({
  id: idSchema,
  sale: idSchema,
  product: idSchema,
  product_name: text,
  variant: nullableId,
  variant_name: text,
  unit_price: storedMoney,
  quantity,
  line_total: storedMoney,
})
const storedPayment = z.strictObject({
  id: idSchema,
  amount: storedMoney,
  method,
  occurred_at: utcMicrosSchema,
  recorded_by: nullableId,
  cash_attached: nullableCashAttachment,
})
const salePayment = storedPayment.extend({ sale: idSchema })
const debtPayment = storedPayment.extend({ debt: idSchema, reversed_at: utcMicrosSchema.optional() })
const returnQuantity = z.strictObject({ item_id: idSchema, quantity })
const saleReturnEntry = z.strictObject({
  id: idSchema,
  is_cancel: flag,
  total: storedMoney,
  debt_reduced: storedMoney,
  refund_cash: storedMoney,
  refund_card: storedMoney,
  refund_other: storedMoney,
  drawer_cash: storedMoney,
  reason: text,
  actor: idSchema,
  occurred_at: utcMicrosSchema,
  client_reference: text,
  lines: returnQuantity.extend({ value: storedMoney }).array(),
})
const sale = z.strictObject({
  id: idSchema,
  order_number: orderNumber,
  occurred_at: utcMicrosSchema,
  total: storedMoney,
  status: saleStatus,
  method,
  amount_paid: storedMoney,
  cash_received: storedMoney.nullish(),
  change: storedMoney.nullish(),
  remaining: storedMoney,
  created_by: nullableId,
  created_by_username: nullableText,
  is_cancelled: flag,
  on_credit: flag,
  client_reference: nullableText,
  notes: text,
  items: saleItem.array(),
  payments: salePayment.array(),
  returns: saleReturnEntry.array(),
})
const saleWriteResult = z.strictObject({ sale, duplicate: flag })
const saleCancelled = saleWriteResult.extend({ return_entry: saleReturnEntry.nullable() })
const saleReturned = saleWriteResult.extend({ return_entry: saleReturnEntry })
const saleCreated = saleWriteResult.extend({ cash_attached: nullableCashAttachment })

const debt = z.strictObject({
  customer_id: idSchema.optional(),
  customer_phone: text.optional(),
  id: idSchema,
  customer_name: text,
  sale: nullableId,
  original_amount: storedMoney,
  remaining_balance: storedMoney,
  status: debtStatus,
  notes: text,
  created_by: nullableId,
  created_at: utcMicrosSchema,
  updated_at: utcMicrosSchema,
  payments: debtPayment.array(),
})
const debtCreated = z.strictObject({ debt, duplicate: flag })
const debtPaymentCreated = debtCreated.extend({
  payment: debtPayment,
  sale: sale.nullable(),
})
// One payment from a customer, spread over their open debts, oldest first. `sale` and
// `order_number` are null for a manual debt. `cash_attached` is null unless the payment was cash.
const customerPaymentLine = z.strictObject({
  id: idSchema,
  debt: idSchema,
  sale: nullableId,
  order_number: orderNumber.nullable(),
  amount: storedMoney,
  remaining: storedMoney,
})
const customerPaymentCreated = z.strictObject({
  customer_id: idSchema,
  customer_name: text,
  customer_phone: nullableText,
  amount: storedMoney,
  method,
  balance_before: wireMoneySchema,
  balance_after: wireMoneySchema,
  occurred_at: utcMicrosSchema,
  recorded_by: idSchema,
  cash_attached: nullableCashAttachment,
  payments: customerPaymentLine.array(),
  duplicate: flag,
})
const outstanding = z.strictObject({
  customer_id: idSchema.optional(),
  customer_phone: text.nullable().optional(),
  customer_name: text,
  total_outstanding: wireMoneySchema,
  count,
})
// One line of the sale behind a debt. `line_total` is before returns.
const ledgerItem = z.strictObject({
  id: idSchema,
  product_name: text,
  variant_name: text,
  unit_price: storedMoney,
  quantity,
  returned_quantity: z.int().nonnegative(),
  line_total: storedMoney,
}).refine(item => item.returned_quantity <= item.quantity, 'More returned than sold')
const ledgerRow = z.strictObject({ id: idSchema, amount: storedMoney, occurred_at: utcMicrosSchema })
const ledgerEntry = z.discriminatedUnion('kind', [
  ledgerRow.extend({
    kind: z.literal('debt'),
    remaining_balance: storedMoney,
    status: debtStatus,
    sale_id: nullableId,
    order_number: orderNumber.nullable(),
    notes: text,
    // The items of the sale this debt came from, in item order. Empty for a debt with no sale.
    items: ledgerItem.array(),
  }),
  ledgerRow.extend({
    kind: z.literal('payment'),
    reversed_at: utcMicrosSchema.optional(),
    method,
    debt_id: idSchema,
    recorded_by: nullableId,
  }),
  // A return, or a whole-sale cancellation, that lowered the customer's debt. `amount` is the
  // debt reduced.
  ledgerRow.extend({
    kind: z.literal('return'),
    debt_id: idSchema,
    sale_id: idSchema,
    order_number: orderNumber,
    is_cancel: flag,
  }),
])
// total_debts - total_paid - total_returned = total_remaining. Debts on a cancelled sale are
// listed in `entries` but counted in none of the totals; the backend works the totals out.
const customerLedger = z.strictObject({
  customer_id: nullableId.optional(),
  customer_phone: text.nullable().optional(),
  customer_name: text,
  entries: ledgerEntry.array(),
  total_debts: wireMoneySchema,
  total_paid: wireMoneySchema,
  total_returned: wireMoneySchema,
  total_remaining: wireMoneySchema,
  debt_count: count,
  payment_count: count,
  return_count: count,
})
const paymentHistoryRow = z.strictObject({
  amount: storedMoney,
  method,
  occurred_at: utcMicrosSchema,
  customer_name: text,
  recorded_by: nullableId,
  cancelled: flag,
})

function paymentHistoryId(kind: 'sale' | 'debt') {
  return z.string().regex(new RegExp(`^${kind}-[1-9][0-9]*$`))
    .refine(value => Number.isSafeInteger(Number(value.slice(5))))
}

const unifiedPayment = z.discriminatedUnion('kind', [
  paymentHistoryRow.extend({
    kind: z.literal('sale'),
    id: paymentHistoryId('sale'),
    sale_id: idSchema,
    debt_id: z.null(),
    order_number: orderNumber,
  }),
  paymentHistoryRow.extend({
    kind: z.literal('debt'),
    id: paymentHistoryId('debt'),
    sale_id: z.null(),
    debt_id: idSchema,
    order_number: z.null(),
  }),
])

const registerSession = z.strictObject({
  id: idSchema,
  status: z.enum(['open', 'closed']),
  opened_at: utcMicrosSchema,
  closed_at: utcMicrosSchema.nullable(),
  opening_float: storedMoney,
  opening_difference: signedMoneySchema.nullable(),
  closing_count: storedMoney.nullable(),
  expected_total: signedMoneySchema.nullable(),
  difference: signedMoneySchema.nullable(),
  opened_by: nullableId,
  opened_by_username: nullableText,
  closed_by: nullableId,
  closed_by_username: nullableText,
  opening_note: text,
  closing_note: text,
})
const registerSummary = z.strictObject({
  opening: wireMoneySchema,
  sales_cash_total: wireMoneySchema,
  sales_cash_count: count,
  debt_cash_total: wireMoneySchema,
  debt_cash_count: count,
  cash_in_total: wireMoneySchema,
  cash_out_total: wireMoneySchema,
  expected: signedMoneySchema,
  counted: wireMoneySchema.nullable(),
  difference: signedMoneySchema.nullable(),
})
const registerCurrentInput = z.strictObject({ blind: flag.optional() })
const registerCurrent = z.union([
  z.strictObject({ session: z.null(), summary: z.null(), last_counted_total: storedMoney.nullable() }),
  z.strictObject({ session: registerSession, summary: registerSummary.nullable(), last_counted_total: storedMoney.nullable() }),
])
const registerOpened = z.strictObject({ session: registerSession, duplicate: flag })
const registerClosed = registerOpened.extend({ summary: registerSummary })
const registerCountFixed = registerOpened
const registerMovement = z.strictObject({
  id: idSchema,
  session: idSchema,
  kind: movementKind,
  amount: storedMoney,
  reason: text,
  sale: nullableId,
  order_number: orderNumber.nullable(),
  sale_payment: nullableId,
  debt_payment: nullableId,
  method: text,
  created_by: nullableId,
  occurred_at: utcMicrosSchema,
})
const cashMovementCreated = z.strictObject({ movement: registerMovement, duplicate: flag })

const preset = z.enum(['today', 'this_week', 'this_month', 'allTime'])
const reportDate = utcMicrosSchema.or(z.literal(''))
const countAndTotal = z.strictObject({ count, total: wireMoneySchema })
const reportPerson = z.strictObject({ id: idSchema, username: text })
const reportShift = z.strictObject({
  id: idSchema,
  opened_at: utcMicrosSchema,
  closed_at: utcMicrosSchema.nullable(),
  opened_by_username: nullableText,
})
// What one person did in the report's bounds. A removed person has no id and no name.
// The money taken is net of the payments the person reversed, so it can be below zero.
const cashierTotals = z.strictObject({
  user_id: nullableId,
  username: nullableText,
  order_count: count,
  total_sales: wireMoneySchema,
  return_count: count,
  returns_total: wireMoneySchema,
  cash_taken: signedMoneySchema,
  card_taken: signedMoneySchema,
  cash_refunded: wireMoneySchema,
  card_refunded: wireMoneySchema,
})
const salesReport = z.strictObject({
  period_label: preset.or(z.enum(['custom', 'shift'])),
  from_date: reportDate,
  to_date: reportDate,
  summary: z.strictObject({
    total_sales: wireMoneySchema,
    order_count: count,
    average_order: wireMoneySchema,
    // Net: the units sold less the units returned, so it can be below zero (like the net sales).
    total_items_sold: z.int(),
    total_paid: wireMoneySchema,
    total_remaining: wireMoneySchema,
  }),
  cancelled: countAndTotal,
  returns: countAndTotal.extend({
    debt_reduced: wireMoneySchema,
    cash: wireMoneySchema,
    card: wireMoneySchema,
    other: wireMoneySchema,
  }),
  net_sales: signedMoneySchema,
  best_sellers: z.strictObject({
    product_id: idSchema,
    product_name: text,
    variant_id: nullableId,
    variant_name: text,
    quantity_sold: z.int(),
    revenue: signedMoneySchema,
  }).array(),
  split: z.strictObject({
    cash: wireMoneySchema,
    card: wireMoneySchema,
    other: wireMoneySchema,
    pay_later: wireMoneySchema,
  }),
  by_status: z.partialRecord(saleStatus, wireMoneySchema),
  // Net of the payments reversed in the period that were made before it, so below zero is possible.
  collections: z.strictObject({
    debt_payments: signedMoneySchema,
    sale_payments: signedMoneySchema,
    total: signedMoneySchema,
  }),
  manual_debts: countAndTotal,
  // The person the report is limited to, and the drawer session it covers (null for a period).
  cashier: reportPerson.nullable(),
  shift: reportShift.nullable(),
  by_cashier: cashierTotals.array(),
  // Every user, for the cashier filter.
  cashiers: reportPerson.array(),
})

// A document is a list of lines that Rust builds; the screen and the printer draw the same list.
const docLine = z.discriminatedUnion('type', [
  z.strictObject({
    type: z.literal('text'),
    text,
    align: z.enum(['start', 'center', 'end']),
    size: z.enum(['normal', 'large']),
    bold: flag,
  }),
  z.strictObject({ type: z.literal('row'), label: text, value: text, bold: flag }),
  z.strictObject({ type: z.literal('rule') }),
  z.strictObject({ type: z.literal('gap') }),
])
const doc = z.strictObject({ lines: docLine.array() })
const documentImage = z.strictObject({ width: uint32, height: uint32, bits: text })
// One call returns the document and the paper drawn from that same document.
const documentPreview = documentImage.extend({ doc })
const printerInfo = z.strictObject({ name: text, is_default: flag })
const printed = z.strictObject({ printed: z.literal(true) })

export const staffAccessChange = z.enum(['removed', 'reactivated', 'deactivated', 'role_changed', 'password_changed'])
const candidate = z.strictObject({
  candidate_id: candidateId,
  kind: z.enum(['legacy_import', 'backup_restore']),
  source_filename: text,
  schema_version: uint32,
  backup_created_at: utcMicrosSchema.nullable(),
  // A backup always has the shop's name; an old-database import has none (null).
  shop_name: text.nullable(),
  // The backup's own time zone (an IANA name), for the "Restored to" note; an old-database import has none (null).
  time_zone: text.nullable(),
  counts: z.record(text, count),
  anomalies: z.strictObject({ code: text, entity: text, id: nullableId }).array(),
  report_path: text,
  requires_owner_login: flag,
  staff_changes: z.strictObject({ username: text, changes: staffAccessChange.array() }).array().nullable().optional(),
}).nullable()
const backupResult = z.strictObject({
  path: text,
  sha256: z.string().regex(/^[\da-f]{64}$/),
  schema_version: uint32,
  created_at: utcMicrosSchema,
}).nullable()
const dailyCopies = z.strictObject({
  name: text,
  created_at: utcMicrosSchema,
}).array()
// When the automatic copies were last made. The second folder's path is not in this reply.
const backupStatus = z.strictObject({
  last_copy_at: utcMicrosSchema.nullable(),
  second_folder: flag,
  second_copy_at: utcMicrosSchema.nullable(),
})

function committedOperation<const Name extends string, Shape extends z.ZodRawShape>(
  command: Name,
  result: z.ZodObject<Shape>,
) {
  return z.strictObject({
    state: z.literal('committed'),
    command: z.literal(command),
    result: result.extend({ duplicate: z.literal(true) }),
  })
}

const correctionResult = byId.extend({ duplicate: flag })

export const operationLookupSchema = z.discriminatedUnion('state', [
  z.strictObject({ state: z.literal('absent') }),
  z.strictObject({ state: z.literal('mismatch') }),
  z.discriminatedUnion('command', [
    committedOperation('sale_create', saleCreated),
    committedOperation('sale_cancel', saleCancelled),
    committedOperation('sale_return', saleReturned),
    committedOperation('customer_merge', correctionResult),
    committedOperation('debt_payment_move', correctionResult),
    committedOperation('debt_payment_reverse', correctionResult),
    committedOperation('debt_create', debtCreated),
    committedOperation('debt_payment_create', debtPaymentCreated),
    committedOperation('customer_payment_create', customerPaymentCreated),
    committedOperation('register_open', registerOpened),
    committedOperation('cash_movement_create', cashMovementCreated),
  ]),
])

const errorFields = z.strictObject({
  message: text,
  fields: z.record(text, text.array()).optional(),
})

export const apiErrorSchema = z.discriminatedUnion('code', [
  errorFields.extend({
    code: z.literal('price_changed'),
    details: z.strictObject({ variants: variant.array().min(1) }),
  }),
  errorFields.extend({
    code: z.literal('credit_limit'),
    details: z.strictObject({ limit: wireMoneySchema, balance: wireMoneySchema }),
  }),
  errorFields.extend({
    code: z.literal('cash_short'),
    details: z.strictObject({ short_by: storedMoney }),
  }),
  errorFields.extend({
    code: z.literal('duplicate_name'),
    details: z.strictObject({ name: text }),
  }),
  errorFields.extend({
    code: z.literal('name_too_long'),
    details: z.strictObject({ max: z.literal(80) }),
  }),
  errorFields.extend({
    code: z.literal('validation'),
    details: z.strictObject({ field: z.literal('cash_received') }).optional(),
  }),
  errorFields.extend({
    code: z.literal('too_many_attempts'),
    details: z.strictObject({ retry_after_seconds: z.number().int().positive() }),
  }),
  errorFields.extend({
    code: z.literal('legacy_reference_unverifiable'),
    details: z.strictObject({ sale_id: idSchema }),
  }),
  errorFields.extend({
    code: z.literal('protected_history'),
    details: z.strictObject({ variant_ids: idSchema.array().min(1) }).optional(),
  }),
  errorFields.extend({
    code: z.literal('not_sellable'),
    details: z.strictObject({ variants: idSchema.array().min(1) }).optional(),
  }),
  errorFields.extend({
    code: z.enum([
      'unauthenticated', 'stale_session', 'forbidden', 'must_change_password',
      'not_found', 'database_busy', 'storage_full', 'storage_error',
      'recovery_required', 'maintenance_in_progress', 'internal',
      'reference_conflict', 'outcome_unknown',
      'invalid_backup', 'unsupported_schema', 'import_invalid', 'candidate_expired',
      'setup_already_completed', 'invalid_credentials', 'already_authenticated',
      'username_taken', 'self_deactivation', 'last_admin',
      'overpayment', 'register_required', 'insufficient_drawer_cash', 'cancelled', 'linked_amount_immutable',
      'below_paid', 'inconsistent_balance', 'payment_changed', 'register_already_open', 'register_closed',
      'printer_missing', 'print_failed', 'print_unsupported',
      'printer_offline', 'printer_paper_out', 'printer_timeout',
      'session_locked', 'same_password', 'recovery_unavailable', 'invalid_recovery_code',
    ]),
    details: z.never().optional(),
  }),
])

const login = z.strictObject({ username: text, password: text })
const changePassword = z.strictObject({ current: text, new_password: text })
const resetPassword = z.strictObject({ user_id: idSchema, new_password: text })
const ownPassword = z.strictObject({ password: text })
const recover = z.strictObject({ recovery_code: text, new_password: text })
const userUpdate = byId.extend({ role: role.optional(), is_active: flag.optional() })

const productFilter = z.strictObject({
  search: text.optional(),
  category: text.optional(),
  is_active: flag.optional(),
  ordering: z.enum([
    'name', '-name', 'price', '-price', 'created_at', '-created_at', 'category', '-category',
  ]).optional(),
})
const variantFilter = z.strictObject({ product: idSchema.optional(), is_active: flag.optional() })
const variantSave = z.strictObject({
  id: nullableId,
  name: text,
  price: moneyInputSchema,
  is_active: flag,
})
const productSave = z.strictObject({
  id: nullableId,
  name: text,
  category: text,
  is_active: flag,
  variants: variantSave.array(),
})
const setActive = byId.extend({ is_active: flag })
const forceDelete = byId.extend({ force: flag.optional() })
const setupValues = z.strictObject({ shop_name: text, language, currency: text })
// The shop's business day ends at "HH:MM" from "00:00" to "06:00". Rust checks the same rule.
export const dayEndPattern = /^(?:0[0-5]:[0-5]\d|06:00)$/
const settingsSave = z.strictObject({
  values: setupValues.partial().extend({
    receipt_header: text.optional(),
    receipt_footer: text.optional(),
    auto_print: z.enum(['0', '1']).optional(),
    // Empty means the Windows default printer. The paper is 58 or 80 mm wide.
    printer_name: text.optional(),
    paper_width: z.enum(['58', '80']).optional(),
    // Whole minutes, 1 to 60, or 0 for no automatic lock.
    idle_lock_minutes: text.regex(/^(?:[1-5]?\d|60)$/).optional(),
    // An IANA zone name, such as "Asia/Damascus". Rust checks the name against its own list.
    time_zone: text.optional(),
    day_ends_at: text.regex(dayEndPattern).optional(),
  }),
})
const auditFilter = z.strictObject({
  action: text.optional(),
  entity_type: text.optional(),
  user: idSchema.optional(),
  search: text.optional(),
  ...paging,
})

// Rust resolves bounds against the shop calendar and checks ordering and DST.
const period = z.strictObject({
  preset: preset.optional(),
  from_date: text.optional(),
  to_date: text.optional(),
}).refine(
  value => value.preset === undefined || value.preset === 'allTime'
    || (value.from_date === undefined && value.to_date === undefined),
  { message: 'Use a preset or explicit bounds.' },
)
// A report covers a period or one drawer session (`shift_id`), optionally for one cashier.
const reportInput = period.safeExtend({
  cashier_id: idSchema.optional(),
  shift_id: idSchema.optional(),
}).refine(
  value => value.shift_id === undefined
    || (value.preset === undefined && value.from_date === undefined && value.to_date === undefined),
  { message: 'Use a shift or a period.' },
)
// A receipt takes a sale `id`, a close-out a drawer `id`, a statement the `customer`, a payment
// receipt the `client_reference` of the customer payment, and a report a period or a shift, and
// optionally a cashier. A test print needs only the kind. Times use the shop's time zone.
const documentRequest = z.strictObject({
  customer_id: idSchema.optional(),
  kind: z.enum(['receipt', 'return_receipt', 'closeout', 'statement', 'report', 'test', 'payment_receipt']),
  id: idSchema.optional(),
  client_reference: newReference.optional(),
  customer: text.optional(),
  preset: preset.optional(),
  from_date: text.optional(),
  to_date: text.optional(),
  cashier_id: idSchema.optional(),
  shift_id: idSchema.optional(),
})
const saleFilter = period.safeExtend({
  search: text.optional(),
  ordering: z.enum(['occurred_at', '-occurred_at', 'order_number', '-order_number', 'total', '-total']).optional(),
  status: saleStatus.optional(),
  method: method.optional(),
  is_cancelled: flag.optional(),
  on_credit: flag.optional(),
  ...paging,
})
// `summary` covers every sale the filters find. It comes with the first page and is null after,
// and it is always null for a cashier (the owner's totals would give away the expected cash).
// It counts as the sales report does for the same dates. A sale made and cancelled inside them is
// not an order and adds no sales; `cancelled` counts those. `returned_total` is every return and
// cancel made inside them, on a sale the filters find that was not made and cancelled inside them,
// so `net_sales` (`total_sales - returned_total`) can be below zero.
const salesPage = page(sale).extend({
  summary: z.strictObject({
    order_count: uint32,
    total_sales: wireMoneySchema,
    returned_total: wireMoneySchema,
    net_sales: signedMoneySchema,
    cancelled: countAndTotal,
  }).nullable(),
})
const saleLine = z.strictObject({
  variant: idSchema,
  quantity,
  expected_unit_price: positiveMoneyInput,
})
const saleCreate = z.strictObject({
  customer_id: idSchema.optional(),
  client_reference: newReference,
  lines: saleLine.array().min(1).refine(
    lines => new Set(lines.map(line => line.variant)).size === lines.length,
    { message: 'Use distinct variants.' },
  ),
  method,
  amount_paid: moneyInputSchema,
  cash_received: moneyInputSchema.optional(),
  customer_name: text.optional(),
  notes: text.optional(),
})

const saleCancel = byId.extend({
  client_reference: newReference,
  reason: z.string().trim().min(1).refine(reason => [...reason].length <= 120 && !reason.includes('\0')),
  refund_cash: moneyInputSchema.optional(),
})
const saleReturn = saleCancel.extend({
  lines: returnQuantity.array().min(1).refine(
    lines => new Set(lines.map(line => line.item_id)).size === lines.length,
    { message: 'Use each sale line once.' },
  ),
})

const debtFilter = z.strictObject({
  search: text.optional(),
  status: debtStatus.optional(),
  ordering: z.enum([
    'created_at', '-created_at', 'original_amount', '-original_amount',
    'remaining_balance', '-remaining_balance', 'customer_name', '-customer_name',
  ]).optional(),
  ...paging,
})
const debtCreate = z.strictObject({
  client_reference: newReference,
  customer_id: idSchema.optional(),
  customer_name: text.optional(),
  original_amount: positiveMoneyInput,
  notes: text.optional(),
})
const debtUpdate = byId.extend({
  customer_id: idSchema.optional(),
  customer_name: text.optional(),
  original_amount: positiveMoneyInput.optional(),
  notes: text.optional(),
})
const debtPaymentCreate = z.strictObject({
  client_reference: newReference,
  debt: idSchema,
  amount: positiveMoneyInput,
  method,
})
const customerPaymentCreate = z.strictObject({
  client_reference: newReference,
  customer_id: idSchema,
  amount: positiveMoneyInput,
  method,
})
const customer = z.strictObject({ customer: text.optional(), customer_id: idSchema.optional() })
const account = z.strictObject({
  id: idSchema, name: text, phone: text.nullable(), note: text.nullable(),
  credit_limit: storedMoney.nullable(), balance: wireMoneySchema,
})
const customerDetails = z.strictObject({ name: text, phone: text.nullable().optional(), note: text.nullable().optional() })
const customerUpdate = customerDetails.extend({ id: idSchema, credit_limit: moneyInputSchema.nullable() })
const correction = z.strictObject({ client_reference: newReference, reason: saleCancel.shape.reason })
const correctionById = correction.extend(byId.shape)
const customerMerge = correction.extend({ source: idSchema, target: idSchema })
const paymentMove = correctionById.extend({ debt: idSchema })
const movementFilter = z.strictObject({ session: idSchema.optional() })
const registerOpen = z.strictObject({
  client_reference: newReference,
  opening_float: moneyInputSchema,
  note: text.optional(),
})
const registerClose = byId.extend({ counted_total: moneyInputSchema, note: text.optional() })
const registerCountFix = byId.extend({ counted_total: moneyInputSchema, reason: text })
const cashMovementCreate = z.strictObject({
  client_reference: newReference,
  session: idSchema,
  kind: cashKind,
  amount: positiveMoneyInput,
  reason: text,
})
const paymentFilter = period.safeExtend({ method: method.or(z.literal('all')).optional(), ...paging })
// A lookup also accepts historical reference strings.
// `command` and `request` are the pending write: only that exact request counts as saved.
const operationReference = z.strictObject({
  client_reference: text,
  command: z.enum(['sale_create', 'sale_cancel', 'sale_return', 'debt_create', 'debt_payment_create', 'customer_payment_create', 'register_open', 'cash_movement_create', 'customer_merge', 'debt_payment_move', 'debt_payment_reverse']),
  request: z.record(text, z.unknown()),
})

const setupCreate = login.extend(setupValues.shape)
const candidateById = z.strictObject({ candidate_id: text })
const importApply = candidateById.extend(login.shape)
const importPrepare = z.strictObject({ language: language.optional() })
// Rust's authorization gate requires session_id only in Ready, and candidate
// credentials on recovery apply. The adapter decodes these as optional fields.
const maintenanceSession = z.strictObject({ session_id: text.optional() })
const failureLogList = maintenanceSession.extend({ limit: z.number().int().nonnegative().optional() })
const failureLogEntry = z.strictObject({
  at_utc: utcMicrosSchema,
  kind: text,
  code: text,
  detail: text,
})
export const dailyBackupWarningSchema = z.union([
  z.strictObject({ code: text }),
  z.strictObject({ secondary_code: text }),
  z.strictObject({
    unrecognized: z.number().int().nonnegative(),
    unverifiable: z.number().int().nonnegative(),
    delete_failed: z.number().int().nonnegative(),
    scan_failed: z.boolean(),
  }),
])
const restorePrepare = maintenanceSession.extend({ daily_copy: text.optional(), ...importPrepare.shape })
const candidateDiscard = candidateById.extend(maintenanceSession.shape)
const restoreApply = candidateDiscard.extend({ ...login.partial().shape, confirm_staff_changes: flag.optional() })

function publicCommand<
  const Family extends 'public' | 'dual-mode',
  Input extends z.ZodType,
  Output extends z.ZodType,
>(family: Family, input: Input, output: Output) {
  return { family, input, output, envelope: z.strictObject({ input }) }
}

function authenticatedCommand<Input extends z.ZodType, Output extends z.ZodType>(
  input: Input,
  output: Output,
) {
  return {
    family: 'authenticated' satisfies EnvelopeFamily,
    input,
    output,
    envelope: z.strictObject({ request: z.strictObject({ session_id: text, input }) }),
  }
}

export const commandSchemas = {
  auth_login: publicCommand('public', login, authSession),
  auth_me: publicCommand('public', empty, authSession),
  auth_logout: authenticatedCommand(empty, unitResult),
  auth_change_password: authenticatedCommand(changePassword, authSession),
  auth_reset_password: authenticatedCommand(resetPassword, passwordReset),
  auth_activity: authenticatedCommand(empty, unitResult),
  auth_lock: authenticatedCommand(empty, unitResult),
  auth_unlock: authenticatedCommand(ownPassword, authSession),
  auth_recover: publicCommand('public', recover, recovered),
  recovery_code_get: authenticatedCommand(empty, recoveryCodeStatus),
  recovery_code_create: authenticatedCommand(ownPassword, recoveryCodeCreated),
  users_list: authenticatedCommand(empty, posUser.array()),
  user_create: authenticatedCommand(login.extend({ role }), posUser),
  user_update: authenticatedCommand(userUpdate, posUser),
  products_list: authenticatedCommand(productFilter, product.array()),
  variants_list: authenticatedCommand(variantFilter, variant.array()),
  product_save: authenticatedCommand(productSave, product),
  product_set_active: authenticatedCommand(setActive, product),
  product_delete: authenticatedCommand(forceDelete, deleteResult),
  variant_delete: authenticatedCommand(forceDelete, deleteResult),
  settings_get: authenticatedCommand(empty, setting.array()),
  settings_save: authenticatedCommand(settingsSave, setting.array()),
  audit_list: authenticatedCommand(auditFilter, page(auditEntry)),
  sales_list: authenticatedCommand(saleFilter, salesPage),
  sale_create: authenticatedCommand(saleCreate, saleCreated),
  sale_cancel: authenticatedCommand(saleCancel, saleCancelled),
  sale_return: authenticatedCommand(saleReturn, saleReturned),
  debts_list: authenticatedCommand(debtFilter, page(debt)),
  debt_get: authenticatedCommand(byId, debt),
  debt_create: authenticatedCommand(debtCreate, debtCreated),
  debt_update: authenticatedCommand(debtUpdate, debt),
  debt_delete: authenticatedCommand(byId, deleteResult),
  debt_payment_create: authenticatedCommand(debtPaymentCreate, debtPaymentCreated),
  customer_payment_create: authenticatedCommand(customerPaymentCreate, customerPaymentCreated),
  debts_outstanding: authenticatedCommand(empty, outstanding.array()),
  customer_ledger: authenticatedCommand(customer, customerLedger),
  customers_list: authenticatedCommand(z.strictObject({ search: text.optional() }), account.array()),
  customer_create: authenticatedCommand(customerDetails, account),
  customer_update: authenticatedCommand(customerUpdate, account),
  customer_merge: authenticatedCommand(customerMerge, correctionResult),
  debt_payment_move: authenticatedCommand(paymentMove, correctionResult),
  debt_payment_reverse: authenticatedCommand(correctionById, correctionResult),
  register_current: authenticatedCommand(registerCurrentInput, registerCurrent),
  register_sessions: authenticatedCommand(empty, registerSession.array()),
  register_movements: authenticatedCommand(movementFilter, registerMovement.array()),
  register_open: authenticatedCommand(registerOpen, registerOpened),
  register_close: authenticatedCommand(registerClose, registerClosed),
  register_count_fix: authenticatedCommand(registerCountFix, registerCountFixed),
  cash_movement_create: authenticatedCommand(cashMovementCreate, cashMovementCreated),
  payments_history: authenticatedCommand(paymentFilter, page(unifiedPayment)),
  sales_report: authenticatedCommand(reportInput, salesReport),
  document_image: authenticatedCommand(documentRequest, documentPreview),
  printers_list: authenticatedCommand(empty, printerInfo.array()),
  print_document: authenticatedCommand(documentRequest, printed),
  operation_lookup: authenticatedCommand(operationReference, operationLookupSchema),
  pending_operations_load: authenticatedCommand(empty, text.nullable()),
  pending_operations_save: authenticatedCommand(z.strictObject({ value: text.nullable() }), unitResult),
  pending_operations_others: authenticatedCommand(empty, flag),
  app_status: publicCommand('public', empty, appStatusSchema),
  recovery_retry: publicCommand('public', empty, appStatusSchema),
  setup_create: publicCommand('public', setupCreate, readyStatus.extend({ recovery_code: recoveryCodeSchema })),
  import_prepare: publicCommand('public', importPrepare, candidate),
  import_apply: publicCommand('public', importApply, appStatusSchema),
  backup_create: authenticatedCommand(empty, backupResult),
  backup_location_get: authenticatedCommand(empty, text.nullable()),
  backup_location_set: authenticatedCommand(z.strictObject({ clear: flag.optional() }), text.nullable()),
  backup_status: authenticatedCommand(empty, backupStatus),
  daily_copies_list: publicCommand('dual-mode', maintenanceSession, dailyCopies),
  failure_log_list: publicCommand('dual-mode', failureLogList, failureLogEntry.array()),
  restore_prepare: publicCommand('dual-mode', restorePrepare, candidate),
  restore_apply: publicCommand('dual-mode', restoreApply, appStatusSchema),
  candidate_discard: publicCommand('dual-mode', candidateDiscard, unitResult),
}

export type EnvelopeFamily = 'public' | 'authenticated' | 'dual-mode'
type CommandSchemas = typeof commandSchemas
export type CommandName = keyof CommandSchemas
export type CommandInput<Name extends CommandName> = z.input<CommandSchemas[Name]['input']>
export type CommandEnvelope<Name extends CommandName> = z.input<CommandSchemas[Name]['envelope']>
type CommandOutputs = { [Name in CommandName]: z.output<CommandSchemas[Name]['output']> }
export type CommandOutput<Name extends CommandName> = CommandOutputs[Name]

// This mapped view keeps a generic command name tied to its parsed result.
const outputContracts: { [Name in CommandName]: { output: z.ZodType<CommandOutputs[Name]> } } =
  commandSchemas

export function parseCommandOutput<Name extends CommandName>(
  name: Name,
  payload: unknown,
): CommandOutput<Name> {
  return outputContracts[name].output.parse(payload)
}

export type Id = z.infer<typeof idSchema>
export type MoneyInput = z.infer<typeof moneyInputSchema>
export type WireMoney = z.infer<typeof wireMoneySchema>
export type SignedMoney = z.infer<typeof signedMoneySchema>
export type UtcMicros = z.infer<typeof utcMicrosSchema>
export type AppStatus = z.infer<typeof appStatusSchema>
export type BackupStatus = z.infer<typeof backupStatus>
export type ApiError = z.infer<typeof apiErrorSchema>
export type OperationLookup = z.infer<typeof operationLookupSchema>
export type AuthSession = z.infer<typeof authSession>
export type PosUser = z.infer<typeof posUser>
export type Variant = z.infer<typeof variant>
export type Product = z.infer<typeof product>
export type Sale = z.infer<typeof sale>
export type SalesPage = z.infer<typeof salesPage>
export type SaleCreated = z.infer<typeof saleCreated>
export type Debt = z.infer<typeof debt>
export type DebtPaymentCreated = z.infer<typeof debtPaymentCreated>
export type CustomerPaymentCreated = z.infer<typeof customerPaymentCreated>
export type LedgerEntry = z.infer<typeof ledgerEntry>
export type LedgerItem = z.infer<typeof ledgerItem>
export type CustomerLedger = z.infer<typeof customerLedger>
export type UnifiedPayment = z.infer<typeof unifiedPayment>
export type RegisterSession = z.infer<typeof registerSession>
export type RegisterSummary = z.infer<typeof registerSummary>
export type RegisterMovement = z.infer<typeof registerMovement>
export type SalesReport = z.infer<typeof salesReport>
export type Doc = z.infer<typeof doc>
export type DocumentImage = z.infer<typeof documentImage>
export type DocLine = z.infer<typeof docLine>
export type DocumentRequest = z.infer<typeof documentRequest>
export type PrinterInfo = z.infer<typeof printerInfo>
export type AuditEntry = z.infer<typeof auditEntry>
export type Setting = z.infer<typeof setting>
