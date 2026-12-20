import type { CommandInput, DocumentRequest, Id, SalesReport } from '../api/contracts';
import { wireToCents } from './money';
import { periodParams, type Period } from './period';

interface ReportLine {
  key: 'cash' | 'card' | 'other' | 'later' | 'collected';
  cents: number;
}

export function reportLines({ split, collections }: SalesReport): ReportLine[] {
  const lines: ReportLine[] = [
    { key: 'cash', cents: wireToCents(split.cash) },
    { key: 'card', cents: wireToCents(split.card) },
  ];

  const other = wireToCents(split.other);
  if (other > 0) lines.push({ key: 'other', cents: other });

  lines.push(
    { key: 'later', cents: wireToCents(split.pay_later) },
    { key: 'collected', cents: wireToCents(collections.total) },
  );

  return lines;
}

export interface ReportChoice {
  period: Period;
  cashierId: Id | null;
  shiftId: Id | null;
}

/**
 * The one request for a report. `params` is what the screen asks for and `document` is what the
 * printer and the preview ask for, so the figures and the paper always cover the same thing.
 * A shift stands in for the period (Rust refuses both together). Null while a custom range is
 * unfinished.
 */
export function reportRequests({ period, cashierId, shiftId }: ReportChoice): {
  params: CommandInput<'sales_report'>;
  document: DocumentRequest;
} | null {
  const scope = shiftId === null ? periodParams(period) : { shift_id: shiftId };
  if (scope === null) return null;
  const params = cashierId === null ? scope : { ...scope, cashier_id: cashierId };
  return { params, document: { kind: 'report', ...params } };
}
