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
  // A receipt is printed after its sale or payment is saved, so a failed print says the money part is done.
  const saved = kind === 'receipt' ? t.printing.saleSaved : kind === 'payment_receipt' ? t.printing.paymentSaved : null;
  return { text: `${message}${canRetry && saved ? ` ${saved}` : ''}`, canRetry, missing };
}
