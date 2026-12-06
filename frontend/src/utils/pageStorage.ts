import type { PageId } from '../i18n/types';

const PAGE_KEY = 'safqa.page';

export function readSavedPage(): string | null {
  try {
    return sessionStorage.getItem(PAGE_KEY);
  } catch {
    return null;
  }
}

export function savePage(page: PageId): void {
  try {
    sessionStorage.setItem(PAGE_KEY, page);
  } catch {
    // Navigation still works when storage is unavailable.
  }
}

export function clearSavedPage(): void {
  try {
    sessionStorage.removeItem(PAGE_KEY);
  } catch {
    // There is nothing we can clear when storage is unavailable.
  }
}
