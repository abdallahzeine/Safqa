import { expect, test } from 'vitest'
import { saleKind } from './saleKind.ts'

test('a sale with nothing paid is "later", whatever method was saved with it', () => {
  expect(saleKind({ status: 'debt', method: 'cash' })).toBe('later')
})

test('a part-paid sale is "part", even when the part was paid by card', () => {
  expect(saleKind({ status: 'partial', method: 'card' })).toBe('part')
})

test('a fully paid sale is named after its method', () => {
  expect(saleKind({ status: 'paid', method: 'card' })).toBe('card')
  expect(saleKind({ status: 'paid', method: 'cash' })).toBe('cash')
  expect(saleKind({ status: 'paid', method: 'other' })).toBe('other')
})
