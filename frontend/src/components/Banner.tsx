import { useCallback, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import { BannerContext, useBanner } from './useBanner';
import type { BannerValue } from './useBanner';

type BannerKind = 'error' | 'warning' | 'success';

// Fixed class names so Tailwind/daisyUI generates them (a runtime `alert-${kind}` is never scanned).
const KIND_CLASS: Record<BannerKind, string> = {
  error: 'alert-error',
  warning: 'alert-warning',
  success: 'alert-success',
};

/** One red, yellow or green message with a × button. Red stays until closed or until the next action; yellow and green stay until closed. */
export function Banner({ kind, onClose, children }: { kind: BannerKind; onClose: () => void; children: ReactNode }) {
  const { t } = useLanguage();
  return (
    <div role={kind === 'error' ? 'alert' : 'status'} className={`alert ${KIND_CLASS[kind]} alert-soft py-2 text-sm`}>
      <span className="min-w-0 flex-1 wrap-anywhere">{children}</span>
      <button type="button" className="btn btn-ghost btn-square btn-sm" aria-label={t.common.close} onClick={onClose}>
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}

/** Holds the red and the yellow banner for the whole app. The layout clears them when the page changes. */
export function BannerProvider({ children }: { children: ReactNode }) {
  const [error, setError] = useState<string | null>(null);
  const [warning, setWarning] = useState<string | null>(null);

  // An empty message shows nothing.
  const showError = useCallback((message: string) => {
    const text = message.trim();
    if (text) setError(text);
  }, []);
  const showWarning = useCallback((message: string) => {
    const text = message.trim();
    if (text) setWarning(text);
  }, []);
  const clearError = useCallback(() => setError(null), []);
  const clearWarning = useCallback(() => setWarning(null), []);
  const clear = useCallback(() => {
    setError(null);
    setWarning(null);
  }, []);

  const value = useMemo<BannerValue>(
    () => ({ error, warning, showError, showWarning, clearError, clearWarning, clear }),
    [error, warning, showError, showWarning, clearError, clearWarning, clear],
  );

  return <BannerContext.Provider value={value}>{children}</BannerContext.Provider>;
}

/**
 * The banners at the top of the page content. On a long page it stays at the top of the window, so an
 * error from a button far down is still seen. `className` replaces the default placement (the first-run cards).
 */
export function BannerStack({ className = 'sticky top-2 z-20 mb-4' }: { className?: string }) {
  const { error, warning, clearError, clearWarning } = useBanner();
  if (error === null && warning === null) return null;
  return (
    <div className={`flex flex-col gap-2 ${className}`}>
      {error !== null && (
        <Banner kind="error" onClose={clearError}>
          {error}
        </Banner>
      )}
      {warning !== null && (
        <Banner kind="warning" onClose={clearWarning}>
          {warning}
        </Banner>
      )}
    </div>
  );
}
