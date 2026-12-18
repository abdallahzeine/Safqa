import { expect, test } from 'vitest'
import { duplicateCustomerNames, foldName, matchingAccounts, similarCustomers } from './customerNames.ts'

test('foldName matches the shared 10.2 contract table', () => {
  const cases: readonly [string, string][] = [
    ['  أحمد  ', 'احمد'],
    ['فاطمة', 'فاطمه'],
    ['مصطفى', 'مصطفي'],
    ['مُحَمَّد', 'محمد'],
    ['شـــاي', 'شاي'],
    ['Ahmad   ALI', 'ahmad ali'],
    ['', ''],
  ]
  for (const [input, expected] of cases) {
    expect(foldName(input)).toBe(expected)
  }
})

test('foldName and similarCustomers normalize Arabic letters and Latin case without suggesting exact matches', () => {
  expect(foldName(' أحمد ')).toBe('احمد')
  expect(foldName('فاطمة')).toBe('فاطمه')
  expect(foldName('Ahmad ')).toBe('ahmad')
  expect(similarCustomers('احمد', ['أحمد', 'Ahmad', 'Sara'])).toEqual(['أحمد'])
  expect(similarCustomers('أحمد', ['أحمد'])).toEqual([])
  expect(similarCustomers('ahmad', ['Ahmad', 'احمد'])).toEqual(['Ahmad'])
})

test('duplicateCustomerNames reports variant and exact matches without repeating identical names', () => {
  expect(duplicateCustomerNames('فاطمه', ['فاطمة', 'أحمد'])).toEqual(['فاطمة'])
  expect(duplicateCustomerNames('فاطمة', ['فاطمة', 'أحمد'])).toEqual(['فاطمة'])
  expect(duplicateCustomerNames('  فاطمه  ', ['فاطمة', 'فاطمة', 'فاطمه'])).toEqual(['فاطمه', 'فاطمة'])
  expect(duplicateCustomerNames('سارة', ['فاطمة', 'أحمد'])).toEqual([])
  expect(duplicateCustomerNames('   ', ['فاطمة'])).toEqual([])
})

test('matches by phone and preserves distinct same-name accounts', () => {
  const rows = [{ id: 1, name: 'Ali', phone: '079111' }, { id: 2, name: 'Ali', phone: '079222' }]
  expect(matchingAccounts(' ali ', rows)).toEqual(rows)
  expect(matchingAccounts('9222', rows)).toEqual([rows[1]])
})
