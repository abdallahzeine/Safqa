import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { DocumentPreviewContent } from '../components/DocView';
import { bitsToRgba, decodeBase64, previewCssSize } from './docImage';

function pixel(rgba: Uint8ClampedArray, width: number, x: number, y: number): [number, number, number, number] {
  const i = (y * width + x) * 4;
  return [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
}

describe('docImage', () => {
  it('turns 1-bit row-padded bytes into black and white RGBA pixels', () => {
    const rgba = bitsToRgba(9, 2, new Uint8Array([0x80, 0x80, 0x00, 0x00]));
    expect(rgba.length).toBe(9 * 2 * 4);
    for (let y = 0; y < 2; y++) {
      for (let x = 0; x < 9; x++) {
        const expected = y === 0 && (x === 0 || x === 8) ? [0, 0, 0, 255] : [255, 255, 255, 255];
        expect(pixel(rgba, 9, x, y), `(${x},${y})`).toEqual(expected);
      }
    }
  });

  it('decodes standard base64 into bytes', () => {
    expect(Array.from(decodeBase64('gIAAAA=='))).toEqual([0x80, 0x80, 0x00, 0x00]);
  });

  it('scales thermal dots to half a CSS pixel per dot', () => {
    expect(previewCssSize(576, 400)).toEqual({ width: 288, height: 200 });
    expect(previewCssSize(384, 300)).toEqual({ width: 192, height: 150 });
  });

  it('renders a 288px canvas with the receipt words hidden for screen readers', () => {
    const html = renderToStaticMarkup(
      createElement(DocumentPreviewContent, {
        image: { width: 576, height: 400, bits: '' },
        doc: {
          lines: [
            { type: 'text', text: 'Test Shop', align: 'center', size: 'large', bold: true },
            { type: 'row', label: 'Total', value: '4,000.00', bold: true },
          ],
        },
      }),
    );

    expect(html).toContain('<canvas');
    expect(html).toContain('width="576"');
    expect(html).toContain('height="400"');
    expect(html).toContain('width:288px');
    expect(html).toContain('height:200px');
    expect(html).toContain('class="sr-only"');
    expect(html).toContain('Test Shop');
    expect(html).toContain('Total');
    expect(html).toContain('4,000.00');
  });
});
