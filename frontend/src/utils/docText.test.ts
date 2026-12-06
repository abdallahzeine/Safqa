import { expect, test } from 'vitest';
import type { Doc } from '../api/contracts';
import { docRows } from './docText';

test('keeps every document line in order when preparing the preview', () => {
  const doc: Doc = {
    lines: [
      { type: 'text', text: 'Test Shop', align: 'center', size: 'large', bold: true },
      { type: 'row', label: 'Total', value: '4,000.00', bold: false },
      { type: 'rule' },
      { type: 'gap' },
    ],
  };

  expect(docRows(doc)).toEqual([
    { kind: 'text', text: 'Test Shop', align: 'center', size: 'large', bold: true },
    { kind: 'row', label: 'Total', value: '4,000.00', bold: false },
    { kind: 'rule' },
    { kind: 'gap' },
  ]);
});
