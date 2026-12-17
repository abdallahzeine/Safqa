import { expect, test } from 'vitest'
import { saleKind } from './saleKind.ts'

test('classifies sales as later, part, or their paid method', () => {
  expect(saleKind({ status: 'debt', method: 'cash' })).toBe('later')
  expect(saleKind({ status: 'partial', method: 'card' })).toBe('part')
  expect(saleKind({ status: 'paid', method: 'card' })).toBe('card')
  expect(saleKind({ status: 'paid', method: 'cash' })).toBe('cash')
  expect(saleKind({ status: 'paid', method: 'other' })).toBe('other')
})
