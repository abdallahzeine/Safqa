import { expect, test } from 'vitest';
import { ar } from './ar';

const allowedTokens = new Set(['SYP', 'USB', 'PDF', 'Safqa']);

function findRawText(value: unknown, key: string): string[] {
  if (typeof value === 'string') {
    const tokens = value.replace(/\{[^{}]*\}/g, '').match(/[A-Za-z]+/g) ?? [];
    const unexpected = tokens.filter((token) => !allowedTokens.has(token));
    return unexpected.length === 0 ? [] : [`${key}: ${unexpected.join(', ')}`];
  }

  if (value === null || typeof value !== 'object') return [];

  return Object.entries(value).flatMap(([child, text]) => findRawText(text, `${key}.${child}`));
}

test('Arabic texts contain only the permitted Latin tokens', () => {
  expect(findRawText(ar, 'ar')).toEqual([]);
});
