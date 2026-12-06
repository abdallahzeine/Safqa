// Client-contract tests: what each screen sends to Rust, and that the replies pass the client's
// checks. The replies are written here, so nothing in this file shows what the shop does with a
// request. That is checked against a real database in src-tauri/tests.
import { beforeEach, expect, test, vi } from 'vitest'
import { fake } from '../test/fakeInvoke'
import { api, apiErrorCode, clearSession, currentSession, setSession } from './client'
import { commandSchemas, type CommandName } from './contracts'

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

test('client contract: sign in, add a cashier, reset the password and read the audit entry', async () => {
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
  const audit = [{
    id: 20, user: 1, username: 'owner', action: 'update', entity_type: 'user',
    entity_id: 14, entity_label: 'ليلى', occurred_at: time, details: '{"password_reset":true}',
  }]
  fake.reply('user_create', cashier)
  fake.reply('users_list', [owner, cashier])
  fake.reply('auth_reset_password', reset)
  fake.reply('audit_list', audit)
  fake.reply('user_update', disabled)
  fake.reply('auth_logout', null)
  await expect(api.createPosUser(input)).resolves.toEqual(cashier)
  expectOwnerRequest('user_create', input)
  await expect(api.listPosUsers()).resolves.toEqual([owner, cashier])
  await expect(api.resetPassword(14, 'newpass8')).resolves.toEqual(reset)
  expectOwnerRequest('auth_reset_password', { user_id: 14, new_password: 'newpass8' })
  const filter = { action: 'update', entity_type: 'user', limit: 1 }
  await expect(api.allAudit(filter)).resolves.toEqual(audit)
  expectOwnerRequest('audit_list', filter)
  await expect(api.updatePosUser(14, { is_active: false })).resolves.toEqual(disabled)
  expectOwnerRequest('user_update', { id: 14, is_active: false })
  await expect(api.logout()).resolves.toBeNull()
  expectOwnerRequest('auth_logout', {})
})

test('client contract: changing the password returns the replacement session', async () => {
  setSession(sessionId)
  const replacement = { session_id: '83e52554-991e-4b00-bb84-07883c46cbfe', user: owner, locked: false }
  fake.reply('auth_change_password', replacement)
  await expect(api.changePassword('morning9', 'evening8')).resolves.toEqual(replacement)
  expectOwnerRequest('auth_change_password', { current: 'morning9', new_password: 'evening8' })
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
    customer_name: customer, total_remaining: '45.25', debt_count: 1, payment_count: 0,
    entries: [{
      kind: 'debt', id: 8, amount: '45.25', remaining_balance: '45.25', status: 'open',
      occurred_at: time, sale_id: null, order_number: null, notes: edit.notes,
    }],
  }
  const removed = { id: 8, deleted: true, deactivated: false }
  fake.reply('debts_list', [debt])
  fake.reply('debt_get', debt)
  fake.reply('debt_update', changed)
  fake.reply('debts_outstanding', outstanding)
  fake.reply('customer_ledger', ledger)
  fake.reply('debt_delete', removed)

  await expect(api.allDebts({ search: customer, status: 'open' })).resolves.toEqual([debt])
  expectOwnerRequest('debts_list', { search: customer, status: 'open' })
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

test('client contract: preview and print send the same receipt request', async () => {
  setSession(sessionId)
  const printer = { name: 'Till 80 mm', is_default: true }
  const settings = [{ key: 'printer_name', value: printer.name, updated_at: time }]
  const receipt = { kind: 'receipt', id: 41, utc_offset_minutes: 180 } satisfies Parameters<typeof api.getDocument>[0]
  const doc = { lines: [
    { type: 'text', text: 'بقالة الياسمين', align: 'center', size: 'large', bold: true },
    { type: 'row', label: 'الإجمالي', value: '7.05', bold: true },
  ] }
  fake.reply('settings_get', settings)
  fake.reply('printers_list', [printer])
  fake.reply('document_get', doc)
  fake.reply('print_document', { printed: true })
  await expect(api.getSettings()).resolves.toEqual(settings)
  await expect(api.printersList()).resolves.toEqual([printer])
  await expect(api.getDocument(receipt)).resolves.toEqual(doc)
  await expect(api.printDocument(receipt)).resolves.toEqual({ printed: true })
  expectOwnerRequest('document_get', receipt)
  expectOwnerRequest('print_document', receipt)
})

test('client contract: setup and import are public calls, backup sends the owner session', async () => {
  const form = { shop_name: 'Corner Shop', currency: 'JOD', language: 'en', username: 'owner', password: 'morning9' } satisfies Parameters<typeof api.setupCreate>[0]
  const ready = { state: 'ready', schema_version: 2, dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80', reason: null }
  const importInput = { candidate_id: '72ab26fb-1521-4bc0-9af3-bc718b14fe99', username: 'owner', password: 'morning9' }
  const backup = {
    path: 'E:\\Backups\\corner-shop.sqlite3',
    sha256: '1a3c5473dad29f9fca1c02f07d118d2afc393a453e2f2ca69874e2b56108c642',
    schema_version: 2,
    created_at: time,
  }
  fake.reply('import_prepare', null)
  fake.fail('import_apply', { code: 'candidate_expired', message: 'Prepare the candidate again.' })
  const created = { ...ready, recovery_code: '7K3M-0QX9-B2RT-H8VW' }
  fake.reply('setup_create', created)
  fake.reply('backup_create', backup)
  await expect(api.importPrepare({ language: 'en' })).resolves.toBeNull()
  expect(fake.calls('import_prepare')).toEqual([{ input: { language: 'en' } }])
  const expired = await api.importApply(importInput).catch((error: unknown) => error)
  expect(apiErrorCode(expired)).toBe('candidate_expired')
  expect(fake.calls('import_apply')).toEqual([{ input: importInput }])
  await expect(api.setupCreate(form)).resolves.toEqual(created)
  expect(fake.calls('setup_create')).toEqual([{ input: form }])
  setSession(sessionId)
  await expect(api.backupCreate()).resolves.toEqual(backup)
  expectOwnerRequest('backup_create', {})
})

test('client contract: an old-shop preview and a successful import pass their reply checks', async () => {
  const preview = {
    candidate_id: '72ab26fb-1521-4bc0-9af3-bc718b14fe99',
    kind: 'legacy_import',
    source_filename: 'db.sqlite3',
    schema_version: 2,
    backup_created_at: null,
    shop_name: null,
    counts: { users: 3, products: 2, sales: 3, debts: 2 },
    anomalies: [{ code: 'unusable_password', entity: 'auth_user', id: 3 }],
    report_path: 'C:\\Temp\\import-report.json',
    requires_owner_login: true,
  }
  const ready = { state: 'ready', schema_version: 2, dataset_epoch: '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80', reason: null }
  const input = { candidate_id: preview.candidate_id, username: 'abu_ali', password: 'OldOwner#2026' }
  fake.reply('import_prepare', preview)
  fake.reply('import_apply', ready)

  await expect(api.importPrepare({ language: 'ar' })).resolves.toEqual(preview)
  await expect(api.importApply(input)).resolves.toEqual(ready)
  expect(fake.calls('import_apply')).toEqual([{ input }])
  expect(currentSession()).toBeNull()

  // "ready" without a data set id is not a shop status: it is refused, not trusted.
  fake.reply('import_apply', { ...ready, dataset_epoch: null })
  const broken = await api.importApply(input).catch((error: unknown) => error)
  expect(apiErrorCode(broken)).toBe('invalid_response')
})

test('client contract: every payment history row says whether its sale or debt is cancelled', () => {
  const shared = { amount: '3.00', method: 'cash', occurred_at: time, recorded_by: 1 }
  const rows = [
    { ...shared, id: 'sale-1', kind: 'sale', sale_id: 1, debt_id: null, customer_name: '', order_number: 1 },
    { ...shared, id: 'debt-1', kind: 'debt', sale_id: null, debt_id: 1, customer_name: 'Ali', order_number: null },
  ]
  const history = commandSchemas.payments_history.output

  expect(history.parse(rows.map((row, index) => ({ ...row, cancelled: index === 0 }))))
    .toMatchObject([{ cancelled: true }, { cancelled: false }])
  for (const row of rows) expect(history.safeParse([row]).success).toBe(false)
})
