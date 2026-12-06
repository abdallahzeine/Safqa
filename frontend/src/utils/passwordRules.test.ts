import { expect, test } from 'vitest'
import { newPasswordProblem, recoveryFormProblem } from './passwordRules'

test('a forced change needs eight characters, a match, and a different password', () => {
  expect(newPasswordProblem('password1', 'short', 'short')).toBe('too_short')
  expect(newPasswordProblem('password1', 'password2', 'password3')).toBe('mismatch')
  expect(newPasswordProblem('password1', 'password1', 'password1')).toBe('same')
  expect(newPasswordProblem('password1', 'password2', 'password2')).toBeNull()
  // Eight Unicode characters, not bytes.
  expect(newPasswordProblem('', 'كلمةسرطو', 'كلمةسرطو')).toBeNull()
})

test('the forgot-password form needs a code and a confirmed new password', () => {
  expect(recoveryFormProblem({ code: '  ', password: 'password1', confirm: 'password1' })).toEqual({ code: 'required' })
  expect(recoveryFormProblem({ code: 'ABCD', password: 'short', confirm: 'other' })).toEqual({ password: 'too_short', confirm: 'mismatch' })
  expect(recoveryFormProblem({ code: 'abcd-efgh-jkmn-pqrs', password: 'password1', confirm: 'password1' })).toEqual({})
})
