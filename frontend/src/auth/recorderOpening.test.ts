import { expect, test } from 'vitest'
import { shouldOpenRecorder } from './recorderOpening'

const signIn = 'dataset:7:session'

test('opens a recorder for an unlocked new or changed sign-in, and waits while locked', () => {
  expect(shouldOpenRecorder(signIn, null, false)).toBe(true)
  expect(shouldOpenRecorder(signIn, 'dataset:7:earlier', false)).toBe(true)
  expect(shouldOpenRecorder(signIn, null, true)).toBe(false)
})

test('keeps the current recorder across lock/unlock and opens nothing when signed out', () => {
  expect(shouldOpenRecorder(signIn, signIn, false)).toBe(false)
  expect(shouldOpenRecorder(signIn, signIn, true)).toBe(false)
  expect(shouldOpenRecorder(null, null, false)).toBe(false)
})
