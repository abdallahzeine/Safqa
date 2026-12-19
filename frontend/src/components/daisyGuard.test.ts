// Vitest runs in Node; the app's type settings have no Node types.
// @ts-expect-error Node module, test only
import { readdirSync, readFileSync } from 'node:fs';
// @ts-expect-error Node module, test only
import { dirname, join, relative, resolve } from 'node:path';
// @ts-expect-error Node module, test only
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

export const BANNED_STRINGS: readonly string[] = [
  'keycap',
  'title={username}',
  'list-col-span-full',
  '[44px]',
  'title={product.name}',
  'min-h-11',
  'border-warning/40',
];

type DirEntry = { name: string; isDirectory: () => boolean; isFile: () => boolean };

const SRC_DIR: string = resolve(dirname(fileURLToPath(import.meta.url)), '..');

function collectFiles(dir: string): string[] {
  const files: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true }) as DirEntry[]) {
    const fullPath: string = join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...collectFiles(fullPath));
    } else if (
      entry.isFile() &&
      !entry.name.includes('.test.') &&
      (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx'))
    ) {
      files.push(fullPath);
    }
  }
  return files;
}

test('source files do not contain banned non-daisyUI patterns', () => {
  const files: string[] = [...collectFiles(SRC_DIR), join(SRC_DIR, 'index.css')];
  const violations: string[] = [];

  for (const file of files) {
    const lines = (readFileSync(file, 'utf8') as string).split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      for (const banned of BANNED_STRINGS) {
        if (lines[i].includes(banned)) {
          violations.push(`${relative(SRC_DIR, file)}:${i + 1}: contains "${banned}"`);
        }
      }
    }
  }

  expect(violations, violations.join('\n')).toEqual([]);
});
