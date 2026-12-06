import { expect, test } from 'vitest'
import { categoryChips } from './categoryChips.ts'

test('counts all products and lists named categories in order', () => {
  const products = [
    { name: 'Rice', category: 'Food' },
    { name: 'Tea', category: 'Drinks' },
    { name: 'Soap', category: '' },
    { name: 'Sugar', category: 'Food' },
  ]

  expect(categoryChips(products)).toEqual([
    { key: 'all', count: 4 },
    { key: 'cat:Drinks', name: 'Drinks', count: 1 },
    { key: 'cat:Food', name: 'Food', count: 2 },
  ])
})
