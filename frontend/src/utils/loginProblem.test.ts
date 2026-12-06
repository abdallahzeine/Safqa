import { expect, test } from 'vitest'
import { loginProblem } from './loginProblem.ts'

test('asks for a username when it is empty', () => {
  expect(loginProblem('', 'x')).toBe('need_username')
})

test('asks for a password when it is empty', () => {
  expect(loginProblem('owner', '')).toBe('need_password')
})

test('asks for a username when it contains only spaces', () => {
  expect(loginProblem(' ', 'x')).toBe('need_username')
})

test('accepts a username and password that are filled in', () => {
  expect(loginProblem('owner', 'owner1234')).toBeNull()
})
