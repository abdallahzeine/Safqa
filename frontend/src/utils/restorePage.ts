import type { PosUser } from '../api/client';
import { canOpenPage, PAGE_IDS, type PageId } from '../i18n/types';

export function restorePage(saved: string | null, role: PosUser['role']): PageId {
  const page = PAGE_IDS.find((id) => id === saved);
  return page && canOpenPage(page, role) ? page : 'sales';
}
