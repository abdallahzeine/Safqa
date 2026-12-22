import type { Language } from '../i18n/types'

/** One text per plural form of the language. `{count}` is the number. */
export type CountForms = Record<Intl.LDMLPluralRule, string>

/** "3 items" in the word form the language uses for that number. */
export function itemsCount(n: number, lang: Language, forms: CountForms): string {
  return forms[new Intl.PluralRules(lang).select(n)].replace('{count}', `${n}`)
}
