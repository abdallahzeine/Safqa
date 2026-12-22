import type { CommandInput } from '../api/contracts.ts'
import { MIN_PASSWORD_CHARACTERS } from './passwordRules.ts'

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

// The box each field of a `setup_create` refusal belongs to, and the reason said under it. The window
// only refuses an empty name or a short password itself, so these are the core's other rules.
const REFUSED: Record<string, [keyof NewShopForm, string]> = {
  username: ['username', 'bad_username'],
  shop_name: ['shopName', 'shop_name_long'],
  currency: ['currency', 'currency_long'],
  password: ['password', 'password_long'],
  language: ['language', 'invalid'],
}

/** The boxes Rust refused. Empty when the refusal names none of this form's boxes. */
export function refusedSetupFields(fields: Record<string, string[]> | undefined): NewShopErrors {
  const errors: NewShopErrors = {}
  for (const name of Object.keys(fields ?? {})) {
    const box = REFUSED[name]
    if (box !== undefined) errors[box[0]] = box[1]
  }
  return errors
}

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
