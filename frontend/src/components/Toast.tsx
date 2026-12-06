import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import { ToastContext } from './useToast';
import type { ToastValue, ToastWarningAction } from './useToast';

/** How long the popup stays: long enough to read a file path. */
const POPUP_MS = 8_000;

interface Popup {
  message: string;
  detail?: string;
  warningAction?: ToastWarningAction;
}

/** The one popup, at the top centre, one at a time, with a close button. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const { t } = useLanguage();
  const [popup, setPopup] = useState<Popup | null>(null);
  const timer = useRef<number | undefined>(undefined);

  const dismiss = useCallback(() => {
    window.clearTimeout(timer.current);
    setPopup(null);
  }, []);

  const notify = useCallback<ToastValue['notify']>((message, detail, warningAction) => {
    const text = message.trim();
    if (!text) return;
    window.clearTimeout(timer.current);
    setPopup({ message: text, detail, warningAction });
    timer.current = window.setTimeout(() => setPopup(null), POPUP_MS);
  }, []);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const value = useMemo<ToastValue>(() => ({ notify }), [notify]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      {popup !== null && (
        <div className="toast toast-top toast-center z-[100]">
          <div role="status" className={`alert ${popup.warningAction ? 'alert-warning' : 'alert-success'} max-w-md text-start shadow-lg`}>
            <div className="flex min-w-0 flex-col gap-1">
              <span>{popup.message}</span>
              {popup.detail && (
                <span dir="ltr" className="block font-mono text-xs break-all">
                  {popup.detail}
                </span>
              )}
              {popup.warningAction && (
                <button type="button" className="btn btn-sm btn-ghost self-start" onClick={() => {
                  dismiss();
                  popup.warningAction?.onClick();
                }}>
                  {popup.warningAction.label}
                </button>
              )}
            </div>
            <button type="button" className="btn btn-square btn-ghost btn-sm" aria-label={t.common.close} onClick={dismiss}>
              <X aria-hidden="true" className="size-4" />
            </button>
          </div>
        </div>
      )}
    </ToastContext.Provider>
  );
}
