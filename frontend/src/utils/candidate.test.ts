import { expect, test } from 'vitest'
import { groupWarnings, labelFor } from './candidate'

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
