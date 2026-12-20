// Client-contract tests: what each screen sends to Rust, and that the replies pass the client's
// checks. The replies are written here, so nothing in this file shows what the shop does with a
// request. That is checked against a real database in src-tauri/tests.
import { beforeEach, expect, test, vi } from 'vitest'
import { fake } from '../test/fakeInvoke'
import { memoryStorage } from '../test/memoryStorage'
import { api, apiErrorCode, clearSession, currentSession, setSession } from './client'
import { apiErrorSchema, appStatusSchema, commandSchemas, idSchema, type CommandName } from './contracts'
import { createRecorder } from './recorded'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { printFailureView } from '../utils/printFailure'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const time = '2026-11-29T09:30:00.000000Z'
const owner = { id: 1, username: 'owner', role: 'admin', is_active: true, must_change_password: false, is_admin: true }

function expectOwnerRequest(command: CommandName, input: unknown) {
  expect(fake.calls(command)).toEqual([{ request: { session_id: sessionId, input } }])
}

beforeEach(() => {
  fake.reset()
  clearSession()
})

test('client contract: sign in, staff management, password change, and audit', async () => {
  const login = { session_id: sessionId, user: owner, locked: false }
  const credentials = { username: 'owner', password: 'morning9' }
  fake.reply('auth_login', login)
  fake.reply('auth_me', login)
  await expect(api.login(credentials.username, credentials.password)).resolves.toEqual(login)
  expect(fake.calls('auth_login')).toEqual([{ input: credentials }])
  setSession(sessionId)
  await expect(api.me()).resolves.toEqual(login)

  const input = { username: 'ليلى', password: 'morning8', role: 'user' } satisfies Parameters<typeof api.createPosUser>[0]
  const cashier = { id: 14, username: input.username, role: 'user', is_active: true, must_change_password: true, is_admin: false }
  const disabled = { ...cashier, is_active: false }
  const reset = { user: cashier, reauthenticate: false }
  const replacement = { session_id: '83e52554-991e-4b00-bb84-07883c46cbfe', user: owner, locked: false }
  const audit = [{
    id: 20, user: 1, username: 'owner', action: 'update', entity_type: 'user',
    entity_id: 14, entity_label: 'ليلى', occurred_at: time, details: '{"password_reset":true}',
  }]
  fake.reply('user_create', cashier)
  fake.reply('users_list', [owner, cashier])
  fake.reply('auth_reset_password', reset)
  fake.reply('auth_change_password', replacement)
  fake.reply('audit_list', { rows: audit, next_offset: null })
  fake.reply('user_update', disabled)
  fake.reply('auth_logout', null)
  await expect(api.createPosUser(input)).resolves.toEqual(cashier)
  expectOwnerRequest('user_create', input)
  await expect(api.listPosUsers()).resolves.toEqual([owner, cashier])
  await expect(api.resetPassword(14, 'newpass8')).resolves.toEqual(reset)
  expectOwnerRequest('auth_reset_password', { user_id: 14, new_password: 'newpass8' })
  await expect(api.changePassword('morning9', 'evening8')).resolves.toEqual(replacement)
  expectOwnerRequest('auth_change_password', { current: 'morning9', new_password: 'evening8' })
  const filter = { action: 'update', entity_type: 'user', limit: 1, offset: 0 }
  await expect(api.auditPage(filter)).resolves.toEqual({ rows: audit, next_offset: null })
  expectOwnerRequest('audit_list', filter)
  await expect(api.updatePosUser(14, { is_active: false })).resolves.toEqual(disabled)
  expectOwnerRequest('user_update', { id: 14, is_active: false })
  await expect(api.logout()).resolves.toBeNull()
  expectOwnerRequest('auth_logout', {})
})

test('client contract: a new size, turning a product off and a forced removal', async () => {
  setSession(sessionId)
  const input = {
    id: null, name: 'شاي', category: 'مشروبات', is_active: true,
    variants: [{ id: null, name: 'كبير', price: '1.25', is_active: true }],
  }
  const size = { id: 22, product: 9, name: 'كبير', price: '1.25', is_active: true, sort_order: 0 }
  const product = {
    ...input, id: 9, price: '1.25', created_at: time, updated_at: time, variants: [size],
  }
  const disabled = { ...product, is_active: false }
  const removed = { id: 9, deleted: false, deactivated: true }
  fake.reply('product_save', product)
  fake.reply('products_list', [product])
  fake.reply('variants_list', [size])
  fake.reply('product_set_active', disabled)
  fake.fail('product_delete', { code: 'protected_history', message: 'Product is used in sale history.' })
  fake.reply('variant_delete', { id: 22, deleted: false, deactivated: true })

  await expect(api.productSave(input)).resolves.toEqual(product)
  expectOwnerRequest('product_save', input)
  await expect(api.allProducts({ search: 'شاي', is_active: true })).resolves.toEqual([product])
  expectOwnerRequest('products_list', { search: 'شاي', is_active: true })
  await expect(api.allVariants({ product: 9, is_active: true })).resolves.toEqual([size])
  expectOwnerRequest('variants_list', { product: 9, is_active: true })
  await expect(api.productSetActive(9, false)).resolves.toEqual(disabled)
  expectOwnerRequest('product_set_active', { id: 9, is_active: false })
  const refused = await api.deleteProduct(9).catch((error: unknown) => error)
  expect(apiErrorCode(refused)).toBe('protected_history')
  fake.reply('product_delete', removed)
  await expect(api.deleteProduct(9, true)).resolves.toEqual(removed)
  expect(fake.calls('product_delete')).toEqual([
    { request: { session_id: sessionId, input: { id: 9, force: false } } },
    { request: { session_id: sessionId, input: { id: 9, force: true } } },
  ])
  await expect(api.variantDelete(22, true)).resolves.toEqual({ id: 22, deleted: false, deactivated: true })
  expectOwnerRequest('variant_delete', { id: 22, force: true })
})

// The same sequence runs against a real shop in src-tauri/tests/debts.rs.
test('client contract: the debt screen sends the Arabic customer and exact amounts', async () => {
  setSession(sessionId)
  const customer = 'أحمد'
  const debt = {
    id: 8, customer_name: customer, sale: null, original_amount: '50.00', remaining_balance: '50.00',
    status: 'open', notes: '', created_by: 1, created_at: time, updated_at: time, payments: [],
  }
  const edit = { original_amount: '45.25', notes: 'تصحيح المبلغ' }
  const changed = { ...debt, ...edit, remaining_balance: '45.25' }
  const outstanding = [{ customer_name: customer, total_outstanding: '45.25', count: 1 }]
  const ledger = {
    customer_name: customer, debt_count: 1, payment_count: 0, return_count: 0,
    total_debts: '45.25', total_paid: '0.00', total_returned: '0.00', total_remaining: '45.25',
    entries: [{
      kind: 'debt', id: 8, amount: '45.25', remaining_balance: '45.25', status: 'open',
      occurred_at: time, sale_id: null, order_number: null, notes: edit.notes, items: [],
    }],
  }
  const removed = { id: 8, deleted: true, deactivated: false }
  fake.reply('debts_list', { rows: [debt], next_offset: null })
  fake.reply('debt_get', debt)
  fake.reply('debt_update', changed)
  fake.reply('debts_outstanding', outstanding)
  fake.reply('customer_ledger', ledger)
  fake.reply('debt_delete', removed)

  await expect(api.debtsPage({ search: customer, status: 'open', limit: 21 }))
    .resolves.toEqual({ rows: [debt], next_offset: null })
  expectOwnerRequest('debts_list', { search: customer, status: 'open', limit: 21 })
  await expect(api.getDebt(8)).resolves.toEqual(debt)
  expectOwnerRequest('debt_get', { id: 8 })
  await expect(api.updateDebt(8, edit)).resolves.toEqual(changed)
  expectOwnerRequest('debt_update', { id: 8, ...edit })
  await expect(api.getOutstanding()).resolves.toEqual(outstanding)
  await expect(api.getCustomerHistory(customer)).resolves.toEqual(ledger)
  expectOwnerRequest('customer_ledger', { customer })
  await expect(api.deleteDebt(8)).resolves.toEqual(removed)
  expectOwnerRequest('debt_delete', { id: 8 })
})

test('client contract: debt_update sends customer_id when reassigning a debt', async () => {
  setSession(sessionId)
  const changed = {
    id: 8, customer_id: 2, customer_name: 'Ahmad', sale: null, original_amount: '50.00',
    remaining_balance: '50.00', status: 'open', notes: '', created_by: 1,
    created_at: time, updated_at: time, payments: [],
  }
  fake.reply('debt_update', changed)

  await expect(api.updateDebt(8, { customer_id: 2 })).resolves.toEqual(changed)
  expectOwnerRequest('debt_update', { id: 8, customer_id: 2 })
})

test('client contract: settings, receipt preview and printing send the owner session', async () => {
  setSession(sessionId)
  const printer = { name: 'Till 80 mm', is_default: true }
  const settings = [{ key: 'printer_name', value: printer.name, updated_at: time }]
  const savedFooter = [{ key: 'receipt_footer', value: 'شكراً لزيارتكم', updated_at: time }]
  const receipt = { kind: 'receipt', id: 41 } satisfies Parameters<typeof api.getDocumentImage>[0]
  const preview = {
    width: 576,
    height: 200,
    bits: 'gIAAAA==',
    doc: { lines: [
      { type: 'text', text: 'بقالة الياسمين', align: 'center', size: 'large', bold: true },
      { type: 'row', label: 'الإجمالي', value: '7.05', bold: true },
    ] },
  }
  fake.reply('settings_get', settings)
  fake.reply('settings_save', savedFooter)
  fake.reply('printers_list', [printer])
  fake.reply('document_image', preview)
  fake.reply('print_document', { printed: true })
  await expect(api.getSettings()).resolves.toEqual(settings)
  await expect(api.saveSettings({ receipt_footer: 'شكراً لزيارتكم' })).resolves.toEqual(savedFooter)
  expectOwnerRequest('settings_save', { values: { receipt_footer: 'شكراً لزيارتكم' } })
  await expect(api.printersList()).resolves.toEqual([printer])
  await expect(api.getDocumentImage(receipt)).resolves.toEqual(preview)
  await expect(api.printDocument(receipt)).resolves.toEqual({ printed: true })
  expectOwnerRequest('document_image', receipt)
  expectOwnerRequest('print_document', receipt)
})

test('client contract: setup, legacy import and backup', async () => {
  const form = { shop_name: 'Corner Shop', currency: 'JOD', language: 'en', username: 'owner', password: 'morning9' } satisfies Parameters<typeof api.setupCreate>[0]
  const ready = { state: 'ready', schema_version: 2, dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80', reason: null }
  const preview = {
    candidate_id: '72ab26fb-1521-4bc0-9af3-bc718b14fe99',
    kind: 'legacy_import',
    source_filename: 'db.sqlite3',
    schema_version: 2,
    backup_created_at: null,
    shop_name: null,
    time_zone: null,
    counts: { users: 3, products: 2, sales: 3, debts: 2 },
    anomalies: [{ code: 'unusable_password', entity: 'auth_user', id: 3 }],
    report_path: 'C:\\Temp\\import-report.json',
    requires_owner_login: true,
  }
  const importInput = { candidate_id: preview.candidate_id, username: 'abu_ali', password: 'OldOwner#2026' }
  const backup = {
    path: 'E:\\Backups\\corner-shop.sqlite3',
    sha256: '1a3c5473dad29f9fca1c02f07d118d2afc393a453e2f2ca69874e2b56108c642',
    schema_version: 2,
    created_at: time,
  }
  const created = { ...ready, recovery_code: '7K3M-0QX9-B2RT-H8VW' }

  fake.reply('import_prepare', null)
  await expect(api.importPrepare({ language: 'en' })).resolves.toBeNull()
  expect(fake.calls('import_prepare')).toEqual([{ input: { language: 'en' } }])

  fake.fail('import_apply', { code: 'candidate_expired', message: 'Prepare the candidate again.' })
  const expired = await api.importApply(importInput).catch((error: unknown) => error)
  expect(apiErrorCode(expired)).toBe('candidate_expired')

  fake.reply('import_prepare', preview)
  fake.reply('import_apply', ready)
  await expect(api.importPrepare({ language: 'ar' })).resolves.toEqual(preview)
  await expect(api.importApply(importInput)).resolves.toEqual(ready)
  expect(currentSession()).toBeNull()

  // "ready" without a data set id is not a shop status: it is refused, not trusted.
  fake.reply('import_apply', { ...ready, dataset_epoch: null })
  const broken = await api.importApply(importInput).catch((error: unknown) => error)
  expect(apiErrorCode(broken)).toBe('invalid_response')

  fake.reply('setup_create', created)
  await expect(api.setupCreate(form)).resolves.toEqual(created)
  expect(fake.calls('setup_create')).toEqual([{ input: form }])

  setSession(sessionId)
  fake.reply('backup_create', backup)
  await expect(api.backupCreate()).resolves.toEqual(backup)
  expectOwnerRequest('backup_create', {})
})

test('client contract: first-run restore sends public calls and holds no session', async () => {
  const epoch = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'
  const recovery = { state: 'recovery', schema_version: 2, dataset_epoch: null, reason: 'corrupt_database' }
  const ready = { state: 'ready', schema_version: 2, dataset_epoch: epoch, reason: null }
  const copyTime = '2026-11-27T15:31:42.123000Z'
  const name = 'daily-2026-11-27.sqlite3'
  const preview = {
    candidate_id: '72ab26fb-1521-4bc0-9af3-bc718b14fe99',
    kind: 'backup_restore',
    source_filename: name,
    schema_version: 2,
    backup_created_at: copyTime,
    shop_name: 'بقالة الياسمين',
    time_zone: 'Asia/Riyadh',
    counts: { products: 12, sales: 47, users: 2, open_debts: 3 },
    anomalies: [],
    report_path: '',
    requires_owner_login: true,
  }
  fake.reply('app_status', recovery)
  fake.reply('daily_copies_list', [{ name, created_at: copyTime }])
  fake.reply('restore_prepare', preview)
  fake.reply('restore_apply', ready)
  fake.reply('recovery_retry', ready)

  await expect(api.appStatus()).resolves.toEqual(recovery)
  expect(fake.calls('app_status')).toEqual([{ input: {} }])
  await expect(api.dailyCopiesList()).resolves.toEqual([{ name, created_at: copyTime }])
  await expect(api.restorePrepare({ daily_copy: name })).resolves.toEqual(preview)
  const credentials = { username: 'owner', password: 'morning9' }
  const input = { candidate_id: preview.candidate_id, ...credentials }
  await expect(api.restoreApply(input)).resolves.toEqual(ready)
  expect(fake.calls('restore_prepare')).toEqual([{ input: { daily_copy: name } }])
  expect(fake.calls('restore_apply')).toEqual([{ input }])
  expect(currentSession()).toBeNull()
  await expect(api.recoveryRetry()).resolves.toEqual(ready)
  expect(fake.calls('recovery_retry')).toEqual([{ input: {} }])
})

// The same sequence runs against a real shop in src-tauri/tests/drawer.rs.
test('client contract: drawer close, blind current check, and history reads', async () => {
  setSession(sessionId)
  const opened = '2026-11-29T08:30:00.000000Z'
  const closed = '2026-11-29T16:30:00.000000Z'
  const session = {
    id: 6, status: 'closed', opened_at: opened, closed_at: closed,
    opening_float: '25.00', opening_difference: '-1.50', closing_count: '20.00', expected_total: '20.25', difference: '-0.25',
    opened_by: 7, opened_by_username: 'sara', closed_by: 7, closed_by_username: 'sara',
    opening_note: '', closing_note: 'عد المساء',
  }
  const summary = {
    opening: '25.00', sales_cash_total: '0.00', sales_cash_count: 0,
    debt_cash_total: '0.00', debt_cash_count: 0, cash_in_total: '0.00',
    cash_out_total: '4.75', expected: '20.25', counted: '20.00', difference: '-0.25',
  }
  const movement = {
    id: 17, session: 6, kind: 'cash_out', amount: '4.75', reason: 'أكياس ورقية', method: 'cash',
    sale: null, order_number: null, sale_payment: null, debt_payment: null, created_by: 7, occurred_at: opened,
  }
  const current = { session: null, summary: null, last_counted_total: '20.00' }
  fake.reply('register_close', { session, summary, duplicate: false })
  fake.reply('register_current', current)
  fake.reply('register_sessions', [session])
  fake.reply('register_movements', [movement])

  await expect(api.closeRegister(6, '20.00', 'عد المساء')).resolves.toEqual({ session, summary, duplicate: false })
  await expect(api.getCurrentRegister()).resolves.toEqual(current)
  await expect(api.getCurrentRegister({ blind: true })).resolves.toEqual(current)
  await expect(api.allRegisterSessions()).resolves.toEqual([session])
  await expect(api.allRegisterMovements(6)).resolves.toEqual([movement])
  await expect(api.allRegisterMovements()).resolves.toEqual([movement])
  expectOwnerRequest('register_close', { id: 6, counted_total: '20.00', note: 'عد المساء' })
  expect(fake.calls('register_current')).toEqual([
    { request: { session_id: sessionId, input: {} } },
    { request: { session_id: sessionId, input: { blind: true } } },
  ])
  expect(fake.calls('register_movements')).toEqual([
    { request: { session_id: sessionId, input: { session: 6 } } },
    { request: { session_id: sessionId, input: {} } },
  ])
})

test('client contract: register_count_fix sends id, counted_total and reason and parses the reply', async () => {
  setSession(sessionId)
  const opened = '2026-11-29T08:30:00.000000Z'
  const closed = '2026-11-29T16:30:00.000000Z'
  const session = {
    id: 1, status: 'closed', opened_at: opened, closed_at: closed,
    opening_float: '150.00', opening_difference: null, closing_count: '150.00', expected_total: '150.00', difference: '0.00',
    opened_by: 1, opened_by_username: 'owner', closed_by: 1, closed_by_username: 'owner',
    opening_note: '', closing_note: '',
  }
  fake.reply('register_count_fix', { session, duplicate: false })

  await expect(api.fixRegisterCount(1, '150.00', 'typed one zero too many')).resolves.toEqual({ session, duplicate: false })
  expectOwnerRequest('register_count_fix', { id: 1, counted_total: '150.00', reason: 'typed one zero too many' })
})

// The shop's own behaviour is checked in src-tauri/tests (cancellations_and_returns.rs, reports.rs).
test('client contract: history cancellation and the day report send the order and the date', async () => {
  const reference = '0b1f6a3e-8c2d-4e5f-9a7b-1c3d5e7f9a2b'
  const ready = appStatusSchema.parse({
    state: 'ready', schema_version: 1, dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80', reason: null,
  })
  if (ready.state !== 'ready') throw new Error('the fixture must be a ready status')
  fake.reply('app_status', ready)
  await api.appStatus()
  setSession(sessionId, idSchema.parse(7))

  const saleInput = {
    client_reference: reference,
    lines: [{ variant: 3, quantity: 1, expected_unit_price: '10.00' }],
    method: 'cash' as const,
    amount_paid: '10.00',
  }
  const sale = {
    id: 41, order_number: 12, occurred_at: '2026-11-22T10:15:00.000000Z',
    total: '10.00', status: 'paid', method: 'cash', amount_paid: '10.00', remaining: '0.00',
    created_by: 7, created_by_username: 'ali', is_cancelled: false, on_credit: false, client_reference: reference, notes: '',
    items: [{
      id: 80, sale: 41, product: 5, product_name: 'Tea', variant: 3, variant_name: 'Large',
      unit_price: '10.00', quantity: 1, line_total: '10.00',
    }],
    returns: [],
    payments: [{
      id: 90, sale: 41, amount: '10.00', method: 'cash', occurred_at: '2026-11-22T10:15:00.000000Z',
      recorded_by: 7, cash_attached: true,
    }],
  }
  const foundAgain = { sale, duplicate: true, cash_attached: true }
  const report = {
    period_label: 'custom',
    from_date: '2026-11-21T21:00:00.000000Z',
    to_date: '2026-11-22T20:59:59.999999Z',
    // Net units: the one returned (of a sale from before) is below zero, as the net sales are.
    summary: {
      total_sales: '0.00', order_count: 0, average_order: '0.00', total_items_sold: -1,
      total_paid: '0.00', total_remaining: '0.00',
    },
    cancelled: { count: 1, total: '10.00' },
    returns: { count: 1, total: '10.00', debt_reduced: '0.00', cash: '10.00', card: '0.00', other: '0.00' },
    net_sales: '-10.00',
    best_sellers: [{ product_id: 5, product_name: 'Tea', variant_id: 3, variant_name: 'Large', quantity_sold: -1, revenue: '-10.00' }],
    split: { cash: '0.00', card: '0.00', other: '0.00', pay_later: '0.00' },
    by_status: {},
    collections: { debt_payments: '0.00', sale_payments: '0.00', total: '0.00' },
    manual_debts: { count: 0, total: '0.00' },
    cashier: null,
    shift: null,
    by_cashier: [],
    cashiers: [{ id: 7, username: 'ali' }],
  }
  const date = { from_date: '2026-11-22', to_date: '2026-11-22' }
  const cancelInput = { id: 41, reason: 'Wrong size', client_reference: reference }
  const cancelResult = { sale: { ...sale, is_cancelled: true }, return_entry: null, duplicate: true }

  fake.reply('operation_lookup', { state: 'committed', command: 'sale_create', result: foundAgain })
  const firstPage = {
    rows: [sale], next_offset: null,
    summary: { order_count: 1, total_sales: '10.00', returned_total: '0.00', net_sales: '10.00', cancelled: { count: 0, total: '0.00' } },
  }
  fake.reply('sales_list', firstPage)
  fake.reply('sale_cancel', cancelResult)
  fake.reply('sales_report', report)

  await expect(api.operationLookup('sale_create', saleInput)).resolves.toEqual({
    state: 'committed', command: 'sale_create', result: foundAgain,
  })
  await expect(api.salesPage({ ...date, search: '12', limit: 50, offset: 0 })).resolves.toEqual(firstPage)
  expectOwnerRequest('sales_list', { ...date, search: '12', limit: 50, offset: 0 })
  await expect(createRecorder({ dataset_epoch: ready.dataset_epoch, user_id: idSchema.parse(7) }, memoryStorage())
    .run('sale_cancel', cancelInput)).resolves.toEqual(cancelResult)
  expectOwnerRequest('sale_cancel', cancelInput)
  await expect(api.getSalesReport(date)).resolves.toEqual(report)
  expectOwnerRequest('sales_report', date)
})

test('client contract: every payment history row says whether its sale or debt is cancelled', () => {
  const shared = { amount: '3.00', method: 'cash', occurred_at: time, recorded_by: 1 }
  const rows = [
    { ...shared, id: 'sale-1', kind: 'sale', sale_id: 1, debt_id: null, customer_name: '', order_number: 1 },
    { ...shared, id: 'debt-1', kind: 'debt', sale_id: null, debt_id: 1, customer_name: 'Ali', order_number: null },
  ]
  const history = commandSchemas.payments_history.output

  const withFlags = rows.map((row, index) => ({ ...row, cancelled: index === 0 }))
  expect(history.parse({ rows: withFlags, next_offset: null }).rows)
    .toMatchObject([{ cancelled: true }, { cancelled: false }])
  for (const row of rows) expect(history.safeParse({ rows: [row], next_offset: null }).success).toBe(false)
})

test('client contract: payment history sends the period and method and returns the rows', async () => {
  setSession(sessionId)
  const rows = [{
    amount: '3.00', method: 'cash', occurred_at: time, recorded_by: 1,
    id: 'sale-1', kind: 'sale', sale_id: 1, debt_id: null, customer_name: '', order_number: 1, cancelled: false,
  }]
  const input = { preset: 'today', method: 'cash' } as const
  fake.reply('payments_history', { rows, next_offset: 1 })

  await expect(api.paymentsHistory(input)).resolves.toEqual({ rows, next_offset: 1 })
  expectOwnerRequest('payments_history', input)
  // Later pages ask for their own limit and offset.
  await api.paymentsHistory({ ...input, limit: 50, offset: 50 })
  expect(fake.calls('payments_history')[1]).toEqual({ request: { session_id: sessionId, input: { ...input, limit: 50, offset: 50 } } })
})

test('client contract: the lists that are read a page at a time are named for the page they return', () => {
  for (const name of ['salesPage', 'debtsPage', 'auditPage', 'paymentsHistory']) {
    expect(api, name).toHaveProperty(name)
  }
})

test('document requests carry no caller time offset', () => {
  const documentInput = commandSchemas.document_image.input

  expect(documentInput.safeParse({ kind: 'receipt', id: 1, utc_offset_minutes: 180 }).success).toBe(false)
  expect(documentInput.safeParse({ kind: 'receipt', id: 1 }).success).toBe(true)
  expect(documentInput.safeParse({ kind: 'test' }).success).toBe(true)
})

test('client contract: the day end is 00:00 to 06:00 and the time zone is text', () => {
  const input = commandSchemas.settings_save.input
  const values = (change: Record<string, string>) => ({ values: change })

  for (const good of ['00:00', '00:30', '05:59', '06:00']) {
    expect(input.safeParse(values({ day_ends_at: good })).success, good).toBe(true)
  }
  for (const bad of ['06:01', '06:30', '07:00', '6:00', '24:00', '01:60', '']) {
    expect(input.safeParse(values({ day_ends_at: bad })).success, bad).toBe(false)
  }
  expect(input.safeParse(values({ time_zone: 'Asia/Damascus', day_ends_at: '02:00' })).success).toBe(true)
})

test('client contract: a report is for a period or one shift, and may name one cashier', () => {
  const input = commandSchemas.sales_report.input
  const accepted = [{}, { preset: 'today' }, { shift_id: 3 }, { preset: 'today', cashier_id: 2 }, { shift_id: 3, cashier_id: 2 }]
  const refused = [
    { shift_id: 3, preset: 'today' },
    { shift_id: 3, from_date: '2026-12-01' },
    { shift_id: 3, to_date: '2026-12-01' },
    { shift_id: 0 },
    { cashier_id: 'mo' },
  ]

  for (const value of accepted) expect(input.safeParse(value).success, JSON.stringify(value)).toBe(true)
  for (const value of refused) expect(input.safeParse(value).success, JSON.stringify(value)).toBe(false)
})

test('client contract: a shift report reply names the shift and counts each cashier', () => {
  const output = commandSchemas.sales_report.output
  const shift = { id: 3, opened_at: time, closed_at: null, opened_by_username: 'mo' }
  const person = { id: 2, username: 'mo' }
  const row = {
    user_id: 2, username: 'mo', order_count: 2, total_sales: '20.00', return_count: 1, returns_total: '5.00',
    cash_taken: '15.00', card_taken: '5.00', cash_refunded: '5.00', card_refunded: '0.00',
  }
  const reply = {
    period_label: 'shift',
    from_date: time,
    to_date: '',
    summary: {
      total_sales: '20.00', order_count: 2, average_order: '10.00', total_items_sold: 2,
      total_paid: '20.00', total_remaining: '0.00',
    },
    cancelled: { count: 0, total: '0.00' },
    returns: { count: 1, total: '5.00', debt_reduced: '0.00', cash: '5.00', card: '0.00', other: '0.00' },
    net_sales: '15.00',
    best_sellers: [],
    split: { cash: '15.00', card: '5.00', other: '0.00', pay_later: '0.00' },
    by_status: { paid: '20.00' },
    collections: { debt_payments: '0.00', sale_payments: '0.00', total: '0.00' },
    manual_debts: { count: 0, total: '0.00' },
    cashier: person,
    shift,
    // A person who was removed has no name and no id, but still has a row.
    by_cashier: [row, { ...row, user_id: null, username: null }],
    cashiers: [person, { id: 1, username: 'owner' }],
  }

  expect(output.parse(reply)).toEqual(reply)
  expect(output.safeParse({ ...reply, shift: null, cashier: null, period_label: 'today' }).success).toBe(true)
  expect(output.safeParse({ ...reply, period_label: 'someday' }).success).toBe(false)
  expect(output.safeParse({ ...reply, by_cashier: [{ ...row, extra: 1 }] }).success).toBe(false)
  expect(output.safeParse({ ...reply, by_cashier: [{ ...row, cash_taken: '15' }] }).success).toBe(false)
  expect(output.safeParse({ ...reply, shift: { ...shift, opened_by_username: undefined } }).success).toBe(false)
})

test('client contract: a report can take money back, so collections and the money taken can be below zero', () => {
  const output = commandSchemas.sales_report.output
  const row = {
    user_id: 2, username: 'mo', order_count: 0, total_sales: '0.00', return_count: 1, returns_total: '5.00',
    cash_taken: '-20.00', card_taken: '-3.50', cash_refunded: '5.00', card_refunded: '0.00',
  }
  const reply = {
    period_label: 'custom',
    from_date: time,
    to_date: time,
    summary: {
      total_sales: '0.00', order_count: 0, average_order: '0.00', total_items_sold: -1,
      total_paid: '0.00', total_remaining: '0.00',
    },
    cancelled: { count: 0, total: '0.00' },
    returns: { count: 1, total: '5.00', debt_reduced: '0.00', cash: '5.00', card: '0.00', other: '0.00' },
    net_sales: '-5.00',
    best_sellers: [],
    split: { cash: '0.00', card: '0.00', other: '0.00', pay_later: '0.00' },
    by_status: {},
    collections: { debt_payments: '-20.00', sale_payments: '-3.50', total: '-23.50' },
    manual_debts: { count: 0, total: '0.00' },
    cashier: null,
    shift: null,
    by_cashier: [row],
    cashiers: [{ id: 2, username: 'mo' }],
  }

  expect(output.parse(reply)).toEqual(reply)
  // What came back, and what was sold, is never below zero. Zero has no sign.
  expect(output.safeParse({ ...reply, returns: { ...reply.returns, cash: '-5.00' } }).success).toBe(false)
  expect(output.safeParse({ ...reply, by_cashier: [{ ...row, cash_refunded: '-5.00' }] }).success).toBe(false)
  expect(output.safeParse({ ...reply, summary: { ...reply.summary, total_sales: '-1.00' } }).success).toBe(false)
  expect(output.safeParse({ ...reply, collections: { ...reply.collections, total: '-0.00' } }).success).toBe(false)
})

test('client contract: a printed report can name a cashier or a shift', () => {
  const documentInput = commandSchemas.document_image.input

  expect(documentInput.safeParse({ kind: 'report', preset: 'today', cashier_id: 2 }).success).toBe(true)
  expect(documentInput.safeParse({ kind: 'report', shift_id: 3 }).success).toBe(true)
  expect(documentInput.safeParse({ kind: 'report', shift_id: 0 }).success).toBe(false)
})

test('client contract: not_sellable accepts optional variant ids', () => {
  const base = { code: 'not_sellable', message: 'A sale variant is no longer available.' }
  expect(apiErrorSchema.safeParse(base).success).toBe(true)
  expect(apiErrorSchema.safeParse({ ...base, details: { variants: [2, 3] } }).success).toBe(true)
  expect(apiErrorSchema.safeParse({ ...base, details: { variants: [] } }).success).toBe(false)
  expect(apiErrorSchema.safeParse({ ...base, details: { variants: ['bad'] } }).success).toBe(false)
  expect(apiErrorSchema.safeParse({ ...base, details: { extra: [2] } }).success).toBe(false)
})

test('client contract: the three printer errors are known codes with no details', async () => {
  for (const code of ['printer_offline', 'printer_paper_out', 'printer_timeout'] as const) {
    expect(apiErrorSchema.safeParse({ code, message: 'The printer could not print.' }).success).toBe(true)
    expect(apiErrorSchema.safeParse({ code, message: 'x', details: { extra: 1 } }).success).toBe(false)
  }

  setSession(sessionId)
  fake.fail('print_document', {
    code: 'printer_paper_out',
    message: 'The printer is out of paper or the paper is stuck.',
  })
  const error = await api.printDocument({ kind: 'receipt', id: 7 }).catch((reason: unknown) => reason)
  expect(apiErrorCode(error)).toBe('printer_paper_out')
  expect(printFailureView(error, 'receipt', en)).toEqual({
    text: `${en.errors.printer_paper_out} ${en.printing.saleSaved}`,
    canRetry: true,
    missing: false,
  })
  expect(printFailureView(error, 'receipt', ar)).toEqual({
    text: `${ar.errors.printer_paper_out} ${ar.printing.saleSaved}`,
    canRetry: true,
    missing: false,
  })
})

test('client contract: document_image takes the same request as print_document and returns dimensions, bits and the document', async () => {
  setSession(sessionId)
  const receipt = { kind: 'receipt', id: 41 } satisfies Parameters<typeof api.getDocumentImage>[0]
  expect(commandSchemas.document_image.input).toBe(commandSchemas.print_document.input)
  const doc = { lines: [{ type: 'rule' }, { type: 'gap' }] }
  const preview = { width: 576, height: 200, bits: 'gIAAAA==', doc }
  fake.reply('document_image', preview)
  await expect(api.getDocumentImage(receipt)).resolves.toEqual(preview)
  expectOwnerRequest('document_image', receipt)

  const output = commandSchemas.document_image.output
  expect(output.safeParse({ width: 576, height: 200, bits: 'gIAAAA==' }).success).toBe(false)
  expect(output.safeParse({ ...preview, extra: 1 }).success).toBe(false)
  expect(output.safeParse({ ...preview, doc: { lines: [{ type: 'row' }] } }).success).toBe(false)
})

test('client contract: daily_copies_list accepts more than 14 copies and returns every one intact', async () => {
  // Mirrors retention (14 newest + 30 days + 12 months); 40+ copies is normal after weeks of use.
  const start = Date.UTC(2026, 11, 20, 20, 0, 0)
  const copies = Array.from({ length: 40 }, (_, index) => {
    const at = new Date(start - index * 86_400_000)
    const day = at.toISOString().slice(0, 10)
    return {
      name: `daily-${day}.sqlite3`,
      created_at: `${at.toISOString().slice(0, 19)}.000000Z`,
    }
  })
  fake.reply('daily_copies_list', copies)

  await expect(api.dailyCopiesList()).resolves.toEqual(copies)
  expect(fake.calls('daily_copies_list')).toEqual([{ input: {} }])
})
