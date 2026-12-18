import { expect, test } from 'vitest';
import { restorePage } from './restorePage';

test('restores allowed pages and falls back to sales for restricted, unknown, or missing pages', () => {
  expect(restorePage('reports', 'admin')).toBe('reports');
  expect(restorePage('users', 'user')).toBe('sales');
  expect(restorePage('payments', 'admin')).toBe('sales');
  expect(restorePage(null, 'admin')).toBe('sales');
});

test('a cashier never lands on the reports page, even if it was the saved page', () => {
  expect(restorePage('reports', 'user')).toBe('sales');
  expect(restorePage('reports', 'admin')).toBe('reports');
});
