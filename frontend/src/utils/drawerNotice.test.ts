import { expect, test } from 'vitest'
import { drawerNotice } from './drawerNotice.ts'

test('drawer closed and nothing chosen yet asks to open the drawer', () => {
  expect(drawerNotice(false, null)).toBe('open_drawer')
})

test('drawer closed and cash chosen asks to open the drawer', () => {
  expect(drawerNotice(false, { choice: 'cash' })).toBe('open_drawer')
})

test('drawer closed and card chosen shows nothing', () => {
  expect(drawerNotice(false, { choice: 'card' })).toBeNull()
})

test('drawer closed and part now by card shows nothing', () => {
  expect(drawerNotice(false, { choice: 'part', partMethod: 'card' })).toBeNull()
})

test('drawer open and cash chosen shows nothing', () => {
  expect(drawerNotice(true, { choice: 'cash' })).toBeNull()
})
