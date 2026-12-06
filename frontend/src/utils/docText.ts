import type { Doc, DocLine } from '../api/contracts';

type ViewRow<Line extends DocLine = DocLine> = Line extends DocLine
  ? Omit<Line, 'type'> & { kind: Line['type'] }
  : never;

export function docRows(doc: Doc): ViewRow[] {
  return doc.lines.map((line): ViewRow => {
    switch (line.type) {
      case 'text':
        return { kind: 'text', text: line.text, align: line.align, size: line.size, bold: line.bold };
      case 'row':
        return { kind: 'row', label: line.label, value: line.value, bold: line.bold };
      case 'rule':
        return { kind: 'rule' };
      case 'gap':
        return { kind: 'gap' };
    }
  });
}
