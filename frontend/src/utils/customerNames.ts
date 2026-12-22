import type { CommandOutput } from '../api/contracts'

const ARABIC_MARKS = /[\u0610-\u061a\u064b-\u065f\u0670\u06d6-\u06dc\u06df-\u06e4\u06e7-\u06e8\u06ea-\u06edـ]/gu

export function foldName(name: string): string {
  return name.toLowerCase()
    .replace(ARABIC_MARKS, '')
    .replace(/[أإآ]/gu, 'ا')
    .replace(/ة/gu, 'ه')
    .replace(/ى/gu, 'ي')
    .trim()
    .replace(/\s+/gu, ' ')
}

export function similarCustomers(input: string, names: readonly string[]): string[] {
  const folded = foldName(input)
  return names.filter(name => name !== input && foldName(name) === folded)
}

export function duplicateCustomerNames(input: string, names: readonly string[]): string[] {
  const trimmed = input.trim()
  if (!trimmed) return []
  const exact = names.filter(name => name === trimmed)
  const similar = foldName(trimmed) ? similarCustomers(trimmed, names) : []
  return [...new Set([...exact, ...similar])]
}

export function matchingAccounts<T extends { name: string; phone: string | null }>(query: string, accounts: readonly T[]): T[] {
  const name = foldName(query)
  const phone = query.trim().replace(/[+ ()-]/gu, '')
  return accounts.filter(account =>
    foldName(account.name).includes(name) || (phone !== '' && account.phone?.replace(/[+ ()-]/gu, '').includes(phone)),
  )
}

export type CustomerAccount = CommandOutput<'customers_list'>[number];

export function accountLabel(account: Pick<CustomerAccount, 'name' | 'phone'>) {
  return [account.name, account.phone].filter(Boolean).join(' · ');
}

/**
 * What Enter in the customer search does. `submit` leaves it to the form around the picker; every
 * other answer keeps the form from being submitted.
 */
export function searchEnter<T>(query: string, matches: readonly T[], selected: number | undefined):
  | { kind: 'submit' }
  | { kind: 'select'; account: T }
  | { kind: 'new'; name: string }
  | { kind: 'none' } {
  if (selected !== undefined) return { kind: 'submit' };
  const name = query.trim();
  if (!name) return { kind: 'none' };
  if (matches.length === 1) return { kind: 'select', account: matches[0] };
  return matches.length === 0 ? { kind: 'new', name } : { kind: 'none' };
}
