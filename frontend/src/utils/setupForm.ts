import type { CommandInput } from '../api/contracts.ts'

/** What the first-run screen collects for a new shop. */
export interface NewShopForm {
  shopName: string
  language: string
  currency: string
  username: string
  password: string
  confirm: string
}

export type SetupInput = CommandInput<'setup_create'>

/** Field to message key, for example `{ password: 'too_short', confirm: 'mismatch' }`. */
export type NewShopErrors = Partial<Record<keyof NewShopForm, string>>

export type NewShopResult =
  | { ok: true; input: SetupInput }
  | { ok: false; errors: NewShopErrors }

// The same minimum as Rust's password rule: eight characters, counted as
// Unicode characters, with no trimming.
const MIN_PASSWORD_CHARACTERS = 8

/** The exact `setup_create` input for a new shop, or what is wrong with the form. */
export function validateNewShop(form: NewShopForm): NewShopResult {
  const errors: NewShopErrors = {}
  const shopName = form.shopName.trim()
  const username = form.username.trim()
  const currency = form.currency.trim()
  const language = form.language === 'ar' || form.language === 'en' ? form.language : null

  if (shopName === '') errors.shopName = 'required'
  if (username === '') errors.username = 'required'
  if (currency === '') errors.currency = 'required'
  if (language === null) errors.language = 'invalid'
  if ([...form.password].length < MIN_PASSWORD_CHARACTERS) errors.password = 'too_short'
  if (form.confirm !== form.password) errors.confirm = 'mismatch'

  if (language === null || Object.keys(errors).length > 0) return { ok: false, errors }
  return {
    ok: true,
    input: {
      shop_name: shopName,
      language,
      currency,
      username,
      password: form.password,
    },
  }
}
