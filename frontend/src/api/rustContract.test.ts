// The Rust side and this client must agree. Two cheap checks, no Tauri needed:
// 1. the command names: Rust's one inventory (src-tauri/src/command_names.rs, which build.rs
//    checks against the permission list) against the keys of `commandSchemas`, in order;
// 2. real replies: src-tauri/tests/app_checks.rs writes what Rust really sends for a few
//    commands into a golden file, and this file checks that the client accepts each one.
import { expect, test } from 'vitest'
import { apiErrorSchema, commandSchemas, type CommandName } from './contracts'
import rustInventory from '../../src-tauri/src/command_names.rs?raw'
import wireSamplesText from '../../src-tauri/tests/fixtures/wire-samples.json?raw'

/** The command names in `command_names.rs`, in the order the groups list them. */
function rustCommandNames(source: string): string[] {
  const body = source.split('macro_rules! names')[0]
  return [...body.matchAll(/(?:implemented|unavailable)\s*\[([^\]]*)\]/g)].flatMap((group) =>
    group[1].split(',').map((name) => name.trim()).filter((name) => name !== ''),
  )
}

test('the Rust command inventory and the client command list name the same commands in the same order', () => {
  const rust = rustCommandNames(rustInventory)
  expect(rust).toHaveLength(72)
  expect(Object.keys(commandSchemas)).toEqual(rust)
})

test('rustCommandNames reads every group of the inventory macro', () => {
  const source = `$consumer! {
            implemented [auth_login, auth_me],
            implemented [new_command],
        }
macro_rules! names {
    (@collect [$($all:ident),*] [$($implemented:ident),*];
        implemented [$($name:ident),*], $($rest:tt)*) => {}
}`
  expect(rustCommandNames(source)).toEqual(['auth_login', 'auth_me', 'new_command'])
})

type WireSamples = { outputs: Record<string, unknown>; errors: unknown[] }
const wireSamples = JSON.parse(wireSamplesText) as WireSamples

test('real Rust replies from the golden file pass the client output checks', () => {
  const names = Object.keys(wireSamples.outputs)
  expect(names).toEqual(expect.arrayContaining([
    'app_status', 'sale_create', 'sale_return', 'sale_cancel', 'sales_report', 'document_image',
    'register_current', 'payments_history', 'operation_lookup',
    'sales_list', 'debts_list', 'audit_list',
    'debt_create', 'debt_payment_create', 'register_open', 'cash_movement_create',
    'pending_operations_others', 'backup_status',
  ]))
  for (const name of names) {
    expect(name in commandSchemas, name).toBe(true)
    const result = commandSchemas[name as CommandName].output.safeParse(wireSamples.outputs[name])
    expect(result.error, name).toBeUndefined()
  }
  expect((wireSamples.outputs.payments_history as { rows: unknown[] }).rows.length).toBeGreaterThan(0)
})

test('every paged command has a real sample with another page to come', () => {
  for (const name of ['sales_list', 'debts_list', 'audit_list', 'payments_history']) {
    const sample = wireSamples.outputs[name] as { rows: unknown[]; next_offset: number | null }
    expect(sample.rows.length, name).toBeGreaterThan(0)
    expect(sample.next_offset, name).not.toBeNull()
  }
})

test('real Rust error replies from the golden file pass the client error check', () => {
  expect(wireSamples.errors.length).toBeGreaterThan(0)
  for (const error of wireSamples.errors) {
    const result = apiErrorSchema.safeParse(error)
    expect(result.error, JSON.stringify(error)).toBeUndefined()
  }
})
