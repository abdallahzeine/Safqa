import { expect, test } from 'vitest'
import type { Debt } from '../api/contracts'
import { MOVE_CHOICES, moveChoices, moveRequest } from './moveDestinations'

const at = '2026-11-22T10:15:00.000000Z'
function debt(id: number, change: Partial<Debt> = {}): Debt {
  return {
    id, customer_name: `Customer ${id}`, sale: null, original_amount: '20.00', remaining_balance: '20.00',
    status: 'open', notes: '', created_by: 1, created_at: at as Debt['created_at'], updated_at: at as Debt['updated_at'],
    payments: [], ...change,
  } as Debt
}
const newestFirst = (count: number) => Array.from({ length: count }, (_, index) => debt(count - index))

test('the list asks for the open debts, newest first, 21 at a time: one more than it shows', () => {
  expect(MOVE_CHOICES).toBe(20)
  expect(moveRequest('')).toEqual({ status: 'open', limit: 21 })
})

test('a name or phone typed in the box is sent trimmed, and spaces alone are not a search', () => {
  expect(moveRequest('  Ali ')).toEqual({ status: 'open', search: 'Ali', limit: 21 })
  expect(moveRequest('079 ')).toEqual({ status: 'open', search: '079', limit: 21 })
  expect(moveRequest('   ')).not.toHaveProperty('search')
})

test('the request never sets an offset or an ordering, so the order is the newest first', () => {
  expect(moveRequest('Ali')).not.toHaveProperty('offset')
  expect(moveRequest('Ali')).not.toHaveProperty('ordering')
})

test('at most 20 debts are shown, in the order they came', () => {
  const shown = moveChoices(newestFirst(21), 999, null)
  expect(shown).toHaveLength(20)
  expect(shown.map((row) => row.id)).toEqual(Array.from({ length: 20 }, (_, index) => 21 - index))
})

test('the debt the payment is leaving is left out and the list still fills to 20', () => {
  const rows = newestFirst(21)
  const shown = moveChoices(rows, 15, null)
  expect(shown).toHaveLength(20)
  expect(shown.map((row) => row.id)).not.toContain(15)
  // When the leaving debt is the oldest of the 21, the 20 newest are what is shown.
  expect(moveChoices(rows, 1, null).map((row) => row.id)).toEqual(rows.slice(0, 20).map((row) => row.id))
})

test('a debt that is not open is never offered', () => {
  const rows = [debt(3, { status: 'paid' }), debt(2, { status: 'cancelled' }), debt(1)]
  expect(moveChoices(rows, 99, null).map((row) => row.id)).toEqual([1])
})

test('a short list is shown whole and an empty one is empty', () => {
  expect(moveChoices(newestFirst(3), 2, null).map((row) => row.id)).toEqual([3, 1])
  expect(moveChoices([], 2, null)).toEqual([])
})

test('the debt already chosen stays on the list when a new search no longer finds it', () => {
  const chosen = debt(7)
  const found = [debt(30), debt(29)]
  expect(moveChoices(found, 1, chosen).map((row) => row.id)).toEqual([7, 30, 29])
  // Found again: it is not listed twice.
  expect(moveChoices([debt(30), chosen], 1, chosen).map((row) => row.id)).toEqual([30, 7])
  // It takes the place of the last row, so the list is still 20 at most.
  const crowded = Array.from({ length: 21 }, (_, index) => debt(100 - index))
  const full = moveChoices(crowded, 1, chosen)
  expect(full).toHaveLength(20)
  expect(full.map((row) => row.id)).toEqual([7, ...crowded.slice(0, 19).map((row) => row.id)])
})

test('a chosen debt that is the one being left, or no longer open, is not kept', () => {
  expect(moveChoices([debt(30)], 7, debt(7)).map((row) => row.id)).toEqual([30])
  expect(moveChoices([debt(30)], 1, debt(7, { status: 'paid' })).map((row) => row.id)).toEqual([30])
})
