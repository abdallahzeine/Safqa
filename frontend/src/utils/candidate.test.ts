import { expect, test } from 'vitest'
import { groupWarnings, labelFor, needsStaffAcknowledgment, restoreApplyInput } from './candidate'

test('the import preview groups repeated warnings in their original order', () => {
  expect(groupWarnings([
    { code: 'historical_null_variant' },
    { code: 'unsupported_password_encoding' },
    { code: 'historical_null_variant' },
    { code: 'new_backend_warning' },
  ])).toEqual([
    { code: 'historical_null_variant', count: 2 },
    { code: 'unsupported_password_encoding', count: 1 },
    { code: 'new_backend_warning', count: 1 },
  ])
  const labels = { historical_null_variant: 'مقاس سابق غير متوفر' }
  expect(labelFor(labels, 'historical_null_variant', 'ملاحظة استيراد')).toBe('مقاس سابق غير متوفر')
  expect(labelFor(labels, 'new_backend_warning', 'ملاحظة استيراد')).toBe('ملاحظة استيراد')
  expect(labelFor(labels, 'toString', 'ملاحظة استيراد')).toBe('ملاحظة استيراد')
})

test('a restore that changes staff access is only sent after the owner ticks the acknowledgment', () => {
  const changes = [{ username: 'sara', changes: ['reactivated' as const] }]
  expect(needsStaffAcknowledgment({ staff_changes: changes })).toBe(true)
  expect(needsStaffAcknowledgment({ staff_changes: [] })).toBe(false)
  expect(needsStaffAcknowledgment({ staff_changes: null })).toBe(false)
  expect(needsStaffAcknowledgment({})).toBe(false)

  expect(restoreApplyInput({ candidate_id: 'c', staff_changes: changes }, false)).toBeNull()
  expect(restoreApplyInput({ candidate_id: 'c', staff_changes: changes }, true))
    .toEqual({ candidate_id: 'c', confirm_staff_changes: true })
  // No changes listed: nothing to acknowledge, and nothing is claimed on the owner's behalf.
  expect(restoreApplyInput({ candidate_id: 'c', staff_changes: [] }, false)).toEqual({ candidate_id: 'c' })
})
