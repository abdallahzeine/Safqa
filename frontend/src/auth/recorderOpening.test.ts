import { expect, test } from 'vitest'
import { shouldOpenRecorder } from './recorderOpening'

const signIn = 'dataset:7:session'

test('a new sign-in opens its recorder once the till is unlocked', () => {
  expect(shouldOpenRecorder(signIn, null, false)).toBe(true)
})

test('a locked till waits: Rust refuses to read the saved list until the same person unlocks', () => {
  expect(shouldOpenRecorder(signIn, null, true)).toBe(false)
})

test('a lock and unlock keep the recorder already open for this sign-in', () => {
  expect(shouldOpenRecorder(signIn, signIn, false)).toBe(false)
  expect(shouldOpenRecorder(signIn, signIn, true)).toBe(false)
})

test('a recorder from an earlier sign-in is replaced, and nobody signed in opens nothing', () => {
  expect(shouldOpenRecorder(signIn, 'dataset:7:earlier', false)).toBe(true)
  expect(shouldOpenRecorder(null, null, false)).toBe(false)
})
