// The same minimum as Rust's password rule: eight characters, counted as
// Unicode characters, with no trimming.
export const MIN_PASSWORD_CHARACTERS = 8

/** What is wrong with a new password typed twice, or null. It must differ from the current one. */
export function newPasswordProblem(current: string, next: string, confirm: string): 'too_short' | 'mismatch' | 'same' | null {
  if ([...next].length < MIN_PASSWORD_CHARACTERS) return 'too_short'
  if (next !== confirm) return 'mismatch'
  if (next === current) return 'same'
  return null
}

export interface RecoveryForm {
  code: string
  password: string
  confirm: string
}

/** Field to problem for "Forgot owner password"; empty when the form can be sent. */
export function recoveryFormProblem(form: RecoveryForm): Partial<Record<keyof RecoveryForm, 'required' | 'too_short' | 'mismatch'>> {
  const problems: Partial<Record<keyof RecoveryForm, 'required' | 'too_short' | 'mismatch'>> = {}
  if (form.code.trim() === '') problems.code = 'required'
  if ([...form.password].length < MIN_PASSWORD_CHARACTERS) problems.password = 'too_short'
  if (form.confirm !== form.password) problems.confirm = 'mismatch'
  return problems
}
