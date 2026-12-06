import { expect, test } from 'vitest';
import { restorePage } from './restorePage';

test('restores Reports for an owner', () => {
  expect(restorePage('reports', 'admin')).toBe('reports');
});

test('opens Selling when a cashier last had Users open', () => {
  expect(restorePage('users', 'user')).toBe('sales');
});

test('opens Selling when the saved page has been removed', () => {
  expect(restorePage('payments', 'admin')).toBe('sales');
});

test('opens Selling when there is no saved page', () => {
  expect(restorePage(null, 'admin')).toBe('sales');
});
