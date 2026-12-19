import { expect, test } from 'vitest'
import { HISTORY_PAGE_SIZE, salesRequest } from './salesRequest'
import { DEFAULT_PERIOD, periodParams, type Period } from './period'

const today = periodParams(DEFAULT_PERIOD)
const allTime = periodParams({ ...DEFAULT_PERIOD, preset: 'allTime' })

test('History asks for 50 sales at a time', () => {
  expect(HISTORY_PAGE_SIZE).toBe(50)
})

test('the first page of Today with no filter asks for the day, 50 rows from offset 0', () => {
  expect(salesRequest(today, 'all', '', 0)).toEqual({ preset: 'today', limit: 50, offset: 0 })
})

test('All time sends no dates and still asks for one page', () => {
  expect(salesRequest(allTime, 'all', '', 0)).toEqual({ limit: 50, offset: 0 })
})

test('a later page keeps the same filters and moves the offset', () => {
  expect(salesRequest(today, 'cash', 'ali', 100)).toEqual({
    preset: 'today', status: 'paid', method: 'cash', on_credit: false, is_cancelled: false, search: 'ali', limit: 50, offset: 100,
  })
})

test('each kind in the filter list maps to its own filters, and only Cancelled shows cancelled sales', () => {
  const kinds = {
    cash: { status: 'paid', method: 'cash', on_credit: false, is_cancelled: false },
    card: { status: 'paid', method: 'card', on_credit: false, is_cancelled: false },
    later: { status: 'debt', is_cancelled: false },
    part: { status: 'partial', is_cancelled: false },
    paid_off: { status: 'paid', on_credit: true, is_cancelled: false },
    cancelled: { is_cancelled: true },
  } as const
  for (const [kind, filters] of Object.entries(kinds)) {
    expect(salesRequest(allTime, kind as keyof typeof kinds, '', 0), kind).toEqual({ ...filters, limit: 50, offset: 0 })
  }
})

test('an empty search is not sent', () => {
  expect(salesRequest(today, 'all', '', 0)).not.toHaveProperty('search')
})

test('a custom range that is not finished asks for nothing', () => {
  const unfinished: Period = { ...DEFAULT_PERIOD, preset: 'custom' }
  expect(salesRequest(periodParams(unfinished), 'all', '', 0)).toBeNull()
})
