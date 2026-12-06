export function loginProblem(username: string, password: string): 'need_username' | 'need_password' | null {
  if (username.trim() === '') return 'need_username'
  if (password === '') return 'need_password'
  return null
}
