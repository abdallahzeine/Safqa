import { expect, test } from 'vitest';
import { emptyText } from './emptyText';

const owner = 'admin';
const cashier = 'user';

test('picks the right empty-state message by page, active filter, and user role', () => {
  expect(emptyText('sales', false, cashier)).toBe('empty.salesNone');
  expect(emptyText('sales', true, cashier)).toBe('empty.noMatch');
  expect(emptyText('products', false, cashier)).toBe('empty.productsAskOwner');
  expect(emptyText('products', false, owner)).toBe('empty.productsAddFirst');
  expect(emptyText('history', false, owner)).toBe('empty.historyNone');
});
