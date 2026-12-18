import type { CommandInput } from '../api/contracts';

/** The activity log on Users shows this many entries at a time. */
export const AUDIT_PAGE_SIZE = 50;

/** The request for the page of the log that starts at `offset`: newest first, narrowed by `search` unless it is blank. */
export function auditRequest(offset: number, search = ''): CommandInput<'audit_list'> {
  const term = search.trim();
  return term === '' ? { limit: AUDIT_PAGE_SIZE, offset } : { limit: AUDIT_PAGE_SIZE, offset, search: term };
}
