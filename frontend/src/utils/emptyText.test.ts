import { expect, test } from 'vitest';
import { emptyText } from './emptyText';

// The app's real role values: 'admin' is the owner, 'user' is the cashier.
const owner = 'admin';
const cashier = 'user';

test('a shop with no products says there is nothing to sell yet', () => {
  expect(emptyText('sales', false, cashier)).toBe('empty.salesNone');
});

test('a search with no hits says no matching results, whatever the page', () => {
  expect(emptyText('sales', true, cashier)).toBe('empty.noMatch');
});

test('an empty Products list tells the cashier to ask the owner', () => {
  expect(emptyText('products', false, cashier)).toBe('empty.productsAskOwner');
});

test('an empty Products list tells the owner to add the first product', () => {
  expect(emptyText('products', false, owner)).toBe('empty.productsAddFirst');
});

test('a shop with no sales says no sales yet', () => {
  expect(emptyText('history', false, owner)).toBe('empty.historyNone');
});
