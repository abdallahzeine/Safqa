import { expect, test } from 'vitest'
import { foldName, matchingAccounts, similarCustomers } from './customerNames.ts'

test('foldName and similarCustomers normalize Arabic letters and Latin case without suggesting exact matches', () => {
  expect(foldName(' أحمد ')).toBe('احمد')
  expect(foldName('فاطمة')).toBe('فاطمه')
  expect(foldName('Ahmad ')).toBe('ahmad')
  expect(similarCustomers('احمد', ['أحمد', 'Ahmad', 'Sara'])).toEqual(['أحمد'])
  expect(similarCustomers('أحمد', ['أحمد'])).toEqual([])
  expect(similarCustomers('ahmad', ['Ahmad', 'احمد'])).toEqual(['Ahmad'])
})

test('matches by phone and preserves distinct same-name accounts', () => {
  const rows = [{ id: 1, name: 'Ali', phone: '079111' }, { id: 2, name: 'Ali', phone: '079222' }]
  expect(matchingAccounts(' ali ', rows)).toEqual(rows)
  expect(matchingAccounts('9222', rows)).toEqual([rows[1]])
})
