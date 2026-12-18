import { expect, test } from 'vitest'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { loginProblem, passwordErrorMessage } from './loginProblem.ts'

test('requires non-blank username and non-empty password', () => {
  expect(loginProblem('', 'x')).toBe('need_username')
  expect(loginProblem(' ', 'x')).toBe('need_username')
  expect(loginProblem('owner', '')).toBe('need_password')
  expect(loginProblem('owner', 'owner1234')).toBeNull()
})

test('formats too_many_attempts wait text for sign-in and lock screen in English and Arabic', () => {
  const wait = new DesktopInvokeError({
    kind: 'backend',
    error: {
      code: 'too_many_attempts',
      message: 'Too many wrong passwords. Wait before trying again.',
      details: { retry_after_seconds: 30 },
    },
  })
  const wrong = new DesktopInvokeError({
    kind: 'backend',
    error: {
      code: 'invalid_credentials',
      message: 'Invalid username or password.',
    },
  })

  expect(passwordErrorMessage(wait, en)).toBe('Too many wrong passwords. Try again in 30 seconds.')
  expect(passwordErrorMessage(wait, ar)).toBe('كلمات مرور خاطئة كثيرة. حاول مرة أخرى بعد 30 ثانية.')
  expect(passwordErrorMessage(wrong, en)).toBe(en.errors.invalid_credentials)
  expect(passwordErrorMessage(wrong, ar)).toBe(ar.errors.invalid_credentials)
})
