import { expect, test } from 'vitest'
import { loginProblem } from './loginProblem.ts'

test('requires non-blank username and non-empty password', () => {
  expect(loginProblem('', 'x')).toBe('need_username')
  expect(loginProblem(' ', 'x')).toBe('need_username')
  expect(loginProblem('owner', '')).toBe('need_password')
  expect(loginProblem('owner', 'owner1234')).toBeNull()
})
