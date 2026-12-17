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

// A file saved in the wrong encoding turns every Arabic letter into "?", into the replacement
// character, or into Latin look-alikes such as "Ø§". Arabic asks with "؟", so a plain "?" is never right.
const lostLetters = /[?\uFFFD]|[\u00D8\u00D9\u00DA\u00DB][\u0080-\u00FF\u0152-\u0192\u2010-\u203A]/u;

function findLostLetters(value: unknown, key: string): string[] {
  if (typeof value === 'string') return lostLetters.test(value) ? [key] : [];
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([child, text]) => findLostLetters(text, `${key}.${child}`));
}

test('Arabic texts were not saved as question marks or broken letters', () => {
  expect(findLostLetters(ar, 'ar')).toEqual([]);
});

test('the lost-letter check catches question marks, replacement characters and mojibake', () => {
  const samples = {
    runs: '???? ????',
    one: 'اختر ?لمجلد',
    replaced: 'نسخ �',
    mojibake: 'Ø§Ø®ØªØ±',
    fine: 'هل تريد المتابعة؟ {amount}',
  };
  expect(findLostLetters(samples, 's')).toEqual(['s.runs', 's.one', 's.replaced', 's.mojibake']);
});
