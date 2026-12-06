import { expect, test } from 'vitest'
import { DEFAULT_PERIOD, periodParams, pickedRange } from './period'

test('the report sends an inclusive custom period across a leap day', () => {
  const from = { y: 2024, m: 2, d: 29 }
  const to = { y: 2024, m: 3, d: 1 }
  expect(pickedRange(from, to)).toEqual({ ok: { from: '2024-02-29', to: '2024-03-01' } })
  expect(periodParams({ preset: 'custom', from, to })).toEqual({
    from_date: '2024-02-29',
    to_date: '2024-03-01',
  })
  expect(periodParams({ preset: 'custom', from: to, to: from })).toBeNull()
})

test('presets ignore the old custom range and an incomplete custom range cannot be submitted', () => {
  expect(periodParams(DEFAULT_PERIOD)).toEqual({ preset: 'today' })
  expect(periodParams({ ...DEFAULT_PERIOD, preset: 'this_week' })).toEqual({ preset: 'this_week' })
  expect(periodParams({ ...DEFAULT_PERIOD, preset: 'allTime' })).toEqual({})
  expect(pickedRange(DEFAULT_PERIOD.from, { y: 2026, m: 11, d: 4 })).toBeNull()
  expect(periodParams({ ...DEFAULT_PERIOD, preset: 'custom' })).toBeNull()
})
