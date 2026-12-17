import { expect, test } from 'vitest'
import { drawerNotice } from './drawerNotice.ts'

test('warns to open the drawer only when closed and cash may be taken', () => {
  expect(drawerNotice(false, null)).toBe('open_drawer')
  expect(drawerNotice(false, { choice: 'cash' })).toBe('open_drawer')
  expect(drawerNotice(false, { choice: 'part', partMethod: 'cash' })).toBe('open_drawer')
  expect(drawerNotice(false, { choice: 'card' })).toBeNull()
  expect(drawerNotice(false, { choice: 'later' })).toBeNull()
  expect(drawerNotice(false, { choice: 'part', partMethod: 'card' })).toBeNull()
  expect(drawerNotice(true, { choice: 'cash' })).toBeNull()
})
