import { createContext, useContext } from 'react';

/**
 * The page-level banners: one red (error) and one yellow (warning). A page sets or clears them with
 * `useBanner()`; `BannerStack` (in the layout, or in the first-run cards) shows them above the page.
 */
export interface BannerValue {
  /** The red banner's text, or `null` when there is none. */
  error: string | null;
  /** The yellow banner's text, or `null` when there is none. */
  warning: string | null;
  /** A newer error replaces the one showing. */
  showError: (message: string) => void;
  /** A newer warning replaces the one showing. */
  showWarning: (message: string) => void;
  clearError: () => void;
  clearWarning: () => void;
  /** Both (leaving a page, signing out). */
  clear: () => void;
}

export const BannerContext = createContext<BannerValue | null>(null);

export function useBanner(): BannerValue {
  const ctx = useContext(BannerContext);
  if (!ctx) throw new Error('useBanner must be used within BannerProvider');
  return ctx;
}
