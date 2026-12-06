import { expect, test } from 'vitest'
import { foldName, similarCustomers } from './customerNames.ts'

test('foldName trims whitespace and folds Arabic letters and Latin case', () => {
  expect(foldName(' أحمد ')).toBe('احمد')
  expect(foldName('فاطمة')).toBe('فاطمه')
  expect(foldName('Ahmad ')).toBe('ahmad')
})

test('similarCustomers suggests the stored Arabic spelling', () => {
  expect(similarCustomers('احمد', ['أحمد', 'Ahmad', 'Sara'])).toEqual(['أحمد'])
})

test('similarCustomers skips an exact match', () => {
  expect(similarCustomers('أحمد', ['أحمد'])).toEqual([])
})

test('similarCustomers suggests case variants without transliterating', () => {
  expect(similarCustomers('ahmad', ['Ahmad', 'احمد'])).toEqual(['Ahmad'])
})
