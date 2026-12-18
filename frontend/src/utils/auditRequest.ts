import type { CommandInput } from '../api/contracts';

/** The activity log on Users shows this many entries at a time. */
export const AUDIT_PAGE_SIZE = 50;

/** The request for the page of the log that starts at `offset`: newest first, no filter. */
export function auditRequest(offset: number): CommandInput<'audit_list'> {
  return { limit: AUDIT_PAGE_SIZE, offset };
}
