import { errorMessage, retryAfterSeconds, type ErrorMessages } from '../api/client'

export function loginProblem(username: string, password: string): 'need_username' | 'need_password' | null {
  if (username.trim() === '') return 'need_username'
  if (password === '') return 'need_password'
  return null
}

/** Error text for sign-in and lock-screen password checks, showing the wait time when throttled. */
export function passwordErrorMessage(
  err: unknown,
  t: { auth: { passwordWaitSeconds: string }; errors: ErrorMessages },
): string {
  const seconds = retryAfterSeconds(err)
  if (seconds !== null) return t.auth.passwordWaitSeconds.replace('{seconds}', String(seconds))
  return errorMessage(err, t)
}
