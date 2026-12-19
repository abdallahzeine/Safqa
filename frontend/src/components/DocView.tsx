import { useCallback, useEffect, useRef } from 'react';
import { api } from '../api/client';
import type { Doc, DocumentImage, DocumentRequest } from '../api/contracts';
import { useLoad } from '../hooks';
import { bitsToRgba, decodeBase64, previewCssSize } from '../utils/docImage';
import { docRows } from '../utils/docText';
import { Async } from './ui';

const TEXT_ALIGN = { start: 'text-start', center: 'text-center', end: 'text-end' };

export function DocView({ doc }: { doc: Doc }) {
  return (
    <article className="mx-auto w-full max-w-xs rounded-box bg-base-100 p-3 text-sm leading-relaxed">
      {docRows(doc).map((line, index) => {
        switch (line.kind) {
          case 'text':
            return (
              <p key={index} className={`${TEXT_ALIGN[line.align]} whitespace-pre-wrap wrap-anywhere ${line.size === 'large' ? 'text-lg' : ''} ${line.bold ? 'font-bold' : ''}`}>
                <bdi>{line.text}</bdi>
              </p>
            );
          case 'row':
            return (
              <div key={index} className={`flex justify-between gap-3 ${line.bold ? 'font-bold' : ''}`}>
                <span className="min-w-0 wrap-anywhere text-start"><bdi>{line.label}</bdi></span>
                <span className="min-w-0 wrap-anywhere text-end tabular-nums"><bdi>{line.value}</bdi></span>
              </div>
            );
          case 'rule':
            return <hr key={index} className="my-2 border-0 border-t border-dashed border-base-content/40" />;
          case 'gap':
            return <div key={index} className="h-3" aria-hidden="true" />;
        }
      })}
    </article>
  );
}

function DocImageCanvas({ image }: { image: DocumentImage }) {
  const ref = useRef<HTMLCanvasElement | null>(null);
  const css = previewCssSize(image.width, image.height);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas || image.width === 0 || image.height === 0) return;
    const context = canvas.getContext('2d');
    if (!context) return;
    const rgba = bitsToRgba(image.width, image.height, decodeBase64(image.bits));
    const imageData = context.createImageData(image.width, image.height);
    imageData.data.set(rgba);
    context.putImageData(imageData, 0, 0);
  }, [image]);

  return (
    <canvas
      ref={ref}
      width={image.width}
      height={image.height}
      aria-hidden="true"
      style={{ width: `${css.width}px`, height: `${css.height}px` }}
      className="mx-auto block rounded-box bg-white shadow-sm"
    />
  );
}

export function DocumentPreviewContent({ image, doc }: { image: DocumentImage; doc: Doc }) {
  return (
    <div className="overflow-x-auto">
      <DocImageCanvas image={image} />
      <div className="sr-only">
        <DocView doc={doc} />
      </div>
    </div>
  );
}

export function DocumentPreview({ input }: { input: DocumentRequest }) {
  const fetchPreview = useCallback(async () => {
    const [image, doc] = await Promise.all([api.getDocumentImage(input), api.getDocument(input)]);
    return { input, image, doc };
  }, [input]);
  const { data, loading, error, reload } = useLoad(fetchPreview, null);
  return (
    <Async loading={loading} error={error} onRetry={() => void reload()} rows={2}>
      {data?.input === input && <DocumentPreviewContent image={data.image} doc={data.doc} />}
    </Async>
  );
}
