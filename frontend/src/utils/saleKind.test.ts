import { expect, test } from 'vitest'
import { saleKind } from './saleKind.ts'

const ret = (total: string, is_cancel = false) => ({ is_cancel, total })

test('a sale with nothing paid is later and a part-paid one is part, whatever its method', () => {
  expect(saleKind({ status: 'debt', method: 'cash', on_credit: true, total: '100.00', amount_paid: '0.00', returns: [] })).toBe('later')
  expect(saleKind({ status: 'partial', method: 'card', on_credit: true, total: '100.00', amount_paid: '40.00', returns: [] })).toBe('part')
})

test('a credit sale that is paid up is paid off, not named after the method it was saved with', () => {
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true, total: '100.00', amount_paid: '100.00', returns: [] })).toBe('paid_off')
  expect(saleKind({ status: 'paid', method: 'card', on_credit: true, total: '100.00', amount_paid: '100.00', returns: [] })).toBe('paid_off')
})

test('a sale paid in full at checkout is named after its method', () => {
  expect(saleKind({ status: 'paid', method: 'card', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [] })).toBe('card')
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [] })).toBe('cash')
  expect(saleKind({ status: 'paid', method: 'other', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [] })).toBe('other')
})

test('a fully returned sale is returned whether it was on credit, cash or card', () => {
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true, total: '100.00', amount_paid: '0.00', returns: [ret('100.00')] })).toBe('returned')
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [ret('100.00')] })).toBe('returned')
  expect(saleKind({ status: 'paid', method: 'card', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [ret('40.00'), ret('60.00')] })).toBe('returned')
})

test('a credit sale part-paid then cleared by a return stays paid_off only when payments covered something', () => {
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true, total: '100.00', amount_paid: '40.00', returns: [ret('60.00')] })).toBe('paid_off')
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true, total: '100.00', amount_paid: '0.00', returns: [ret('60.00')] })).toBe('returned')
})

test('a cancel record does not count as a return', () => {
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: true, total: '100.00', amount_paid: '100.00', returns: [ret('100.00', true)] })).toBe('paid_off')
  expect(saleKind({ status: 'paid', method: 'cash', on_credit: false, total: '100.00', amount_paid: '100.00', returns: [ret('100.00', true)] })).toBe('cash')
})
