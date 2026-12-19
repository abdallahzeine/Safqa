import { expect, test } from 'vitest'
import { saleKind } from './saleKind.ts'

test('a sale with nothing paid is later and a part-paid one is part, whatever its method', () => {
  expect(saleKind({ status: 'debt', method: 'cash', on_credit: true })).toBe('later')
  expect(saleKind({ status: 'partial', method: 'card', on_credit: true })).toBe('part')
})

test('a credit sale that is paid up is paid off, not named after the method it was saved with', () => {
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true })).toBe('paid_off')
  expect(saleKind({ status: 'paid', method: 'card', on_credit: true })).toBe('paid_off')
})

test('a sale paid in full at checkout is named after its method', () => {
  expect(saleKind({ status: 'paid', method: 'card', on_credit: false })).toBe('card')
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: false })).toBe('cash')
  expect(saleKind({ status: 'paid', method: 'other', on_credit: false })).toBe('other')
})
