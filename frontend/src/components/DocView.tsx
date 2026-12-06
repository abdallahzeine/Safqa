import { useCallback } from 'react';
import { api } from '../api/client';
import type { Doc, DocumentRequest } from '../api/contracts';
import { useLoad } from '../hooks';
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

export function DocumentPreview({ input }: { input: DocumentRequest }) {
  const fetchDoc = useCallback(async () => ({ input, doc: await api.getDocument(input) }), [input]);
  const { data, loading, error, reload } = useLoad(fetchDoc, null);
  return (
    <Async loading={loading} error={error} onRetry={() => void reload()} rows={2}>
      {data?.input === input && <DocView doc={data.doc} />}
    </Async>
  );
}
