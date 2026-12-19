// Settings asks "is there any sale?" before a currency change, with one page of one sale.
import { beforeEach, expect, test, vi } from 'vitest'
import { fake } from '../test/fakeInvoke'
import { clearSession, setSession } from '../api/client'
import { countSales } from './countSales'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const sale = {
  id: 41, order_number: 12, occurred_at: '2026-11-22T10:15:00.000000Z',
  total: '10.00', status: 'paid', method: 'cash', amount_paid: '10.00', remaining: '0.00',
  created_by: 7, created_by_username: 'ali', is_cancelled: false, on_credit: false, client_reference: null, notes: '',
  items: [], returns: [], payments: [],
}

beforeEach(() => {
  fake.reset()
  clearSession()
  setSession(sessionId)
})

test('with no sale on record the count is 0, found by asking for a page of one', async () => {
  fake.reply('sales_list', {
    rows: [], next_offset: null,
    summary: { order_count: 0, total_sales: '0.00', returned_total: '0.00', net_sales: '0.00', cancelled: { count: 0, total: '0.00' } },
  })

  await expect(countSales()).resolves.toBe(0)

  expect(fake.calls('sales_list')).toEqual([{ request: { session_id: sessionId, input: { limit: 1 } } }])
  expect(fake.calls('sales_report')).toEqual([])
})

test('with a sale on record the count is 1 even when there are many', async () => {
  fake.reply('sales_list', {
    rows: [sale], next_offset: 1,
    summary: { order_count: 90, total_sales: '900.00', returned_total: '0.00', net_sales: '900.00', cancelled: { count: 0, total: '0.00' } },
  })

  await expect(countSales()).resolves.toBe(1)
})

test('when the question cannot be answered the shop asks anyway, as if there were a sale', async () => {
  fake.fail('sales_list', { code: 'database_busy', message: 'Storage is busy. Retry the same request.' })

  await expect(countSales()).resolves.toBe(1)
})
