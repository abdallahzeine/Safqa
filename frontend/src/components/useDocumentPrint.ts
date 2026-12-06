import { useRef, useState } from 'react';
import { api } from '../api/client';
import type { DocumentRequest } from '../api/contracts';

export type PrinterSettingsLink = { openPrinterSettings: () => void };

type PrintFailure = { input: DocumentRequest; error: unknown };

export function useDocumentPrint() {
  const active = useRef(new Set<string>());
  const [printing, setPrinting] = useState<ReadonlySet<string>>(() => new Set());
  const [failure, setFailure] = useState<PrintFailure | null>(null);

  async function print(input: DocumentRequest) {
    const key = JSON.stringify(input);
    if (active.current.has(key)) return;
    active.current.add(key);
    setPrinting(new Set(active.current));
    try {
      await api.printDocument(input);
      setFailure((current) => current && JSON.stringify(current.input) === key ? null : current);
    } catch (error) {
      setFailure({ input, error });
    } finally {
      active.current.delete(key);
      setPrinting(new Set(active.current));
    }
  }

  return {
    print,
    isPrinting: (input: DocumentRequest) => printing.has(JSON.stringify(input)),
    failure,
    dismissFailure: () => setFailure(null),
  };
}
