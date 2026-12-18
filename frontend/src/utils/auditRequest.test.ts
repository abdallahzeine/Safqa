import { expect, test } from 'vitest'
import { AUDIT_PAGE_SIZE, auditRequest } from './auditRequest'

test('the activity log on Users shows 50 entries at a time', () => {
  expect(AUDIT_PAGE_SIZE).toBe(50)
})

test('the first page asks for 50 entries from offset 0 and sets no filter', () => {
  expect(auditRequest(0)).toEqual({ limit: 50, offset: 0 })
})

test('a later page keeps the page size and moves only the offset', () => {
  expect(auditRequest(50)).toEqual({ limit: 50, offset: 50 })
  expect(auditRequest(184_150)).toEqual({ limit: 50, offset: 184_150 })
})

test('a non-blank search is trimmed and sent, while a blank search is omitted', () => {
  expect(auditRequest(0, 'sara')).toEqual({ limit: 50, offset: 0, search: 'sara' })
  expect(auditRequest(50, '  #3  ')).toEqual({ limit: 50, offset: 50, search: '#3' })
  expect(auditRequest(0, '')).toEqual({ limit: 50, offset: 0 })
  expect(auditRequest(50, '   ')).toEqual({ limit: 50, offset: 50 })
})
