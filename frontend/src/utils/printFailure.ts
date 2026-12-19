import { apiErrorCode, errorMessage } from '../api/client';
import type { DocumentRequest } from '../api/contracts';
import type { Strings } from '../i18n/types';

export type PrintFailureView = { text: string; canRetry: boolean; missing: boolean };

const retryable = new Set<string>([
  'printer_missing',
  'print_failed',
  'printer_offline',
  'printer_paper_out',
  'printer_timeout',
]);

export function printFailureView(error: unknown, kind: DocumentRequest['kind'], t: Strings): PrintFailureView {
  const code = apiErrorCode(error);
  const missing = code === 'printer_missing';
  const canRetry = retryable.has(code);
  const message = missing ? t.printing.printerMissing
    : code === 'print_failed' ? t.printing.printFailed
      : errorMessage(error, t);
  return { text: `${message}${canRetry && kind === 'receipt' ? ` ${t.printing.saleSaved}` : ''}`, canRetry, missing };
}
