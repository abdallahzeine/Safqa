import { expect, test } from 'vitest'
import { movementMissing, returnMissing } from './missingInput.ts'

test('returnMissing reports missing items first when none are selected', () => {
  expect(returnMissing({ cancel: false, selectedCount: 0, reason: '', cashOk: false })).toBe('items')
  expect(returnMissing({ cancel: false, selectedCount: 0, reason: 'Defective', cashOk: true })).toBe('items')
  expect(returnMissing({ cancel: true, selectedCount: 0, reason: 'Mistake', cashOk: true })).toBe('items')
})

test('returnMissing never reports items when cancelling a sale that has items', () => {
  expect(returnMissing({ cancel: true, selectedCount: 2, reason: '', cashOk: true })).toBe('reason')
  expect(returnMissing({ cancel: true, selectedCount: 2, reason: 'Mistake', cashOk: false })).toBe('cash')
  expect(returnMissing({ cancel: true, selectedCount: 2, reason: 'Mistake', cashOk: true })).toBeNull()
})

test('returnMissing checks cash before reason and ignores blank spaces', () => {
  expect(returnMissing({ cancel: false, selectedCount: 1, reason: '', cashOk: false })).toBe('cash')
  expect(returnMissing({ cancel: false, selectedCount: 1, reason: '   ', cashOk: true })).toBe('reason')
  expect(returnMissing({ cancel: false, selectedCount: 1, reason: '  Broken  ', cashOk: true })).toBeNull()
})

test('movementMissing treats blank amount as missing, not invalid', () => {
  expect(movementMissing('', '')).toEqual({ field: 'amount', invalid: false })
  expect(movementMissing('   ', 'Change')).toEqual({ field: 'amount', invalid: false })
})

test('movementMissing treats unreadable, zero, negative, or out-of-range amount as invalid', () => {
  for (const bad of ['abc', '0', '0.00', '٠', '-5', '1.234', '99999999999']) {
    expect(movementMissing(bad, 'Change')).toEqual({ field: 'amount', invalid: true })
    expect(movementMissing(bad, '')).toEqual({ field: 'amount', invalid: true })
  }
})

test('movementMissing reports blank reason only after the amount is valid', () => {
  expect(movementMissing('10.50', '')).toEqual({ field: 'reason', invalid: false })
  expect(movementMissing('١٢.٥', '   ')).toEqual({ field: 'reason', invalid: false })
  expect(movementMissing('10.50', 'Change')).toBeNull()
})
