import { createContext, useCallback, useContext, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';

export type ToastKind = 'info' | 'success' | 'warning' | 'error';

export interface ToastItem {
  id: number;
  kind: ToastKind;
  message: string;
  onRetry?: () => void;
  retryLabel?: string;
}

interface PushOptions {
  onRetry?: () => void;
  retryLabel?: string;
  timeout?: number;
}

interface ToastContextValue {
  push: (message: string, kind?: ToastKind, opts?: PushOptions) => void;
  pushError: (message: string, opts?: PushOptions) => void;
  pushWarning: (message: string, opts?: PushOptions) => void;
  pushSuccess: (message: string, opts?: PushOptions) => void;
  pushInfo: (message: string, opts?: PushOptions) => void;
  dismiss: (id: number) => void;
}

// Fixed class names so Tailwind/daisyUI generates them (a runtime `alert-${kind}` is never scanned).
const ALERT_CLASS: Record<ToastKind, string> = {
  info: 'alert-info',
  success: 'alert-success',
  warning: 'alert-warning',
  error: 'alert-error',
};

const ToastContext = createContext<ToastContextValue | null>(null);

let nextId = 1;

export function ToastProvider({ children }: { children: ReactNode }) {
  const { t: strings } = useLanguage();
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const push = useCallback(
    (message: string, kind: ToastKind = 'info', opts?: PushOptions) => {
      const text = (message ?? '').trim();
      if (!text) return;
      const id = nextId++;
      const item: ToastItem = {
        id,
        kind,
        message: text,
        onRetry: opts?.onRetry,
        retryLabel: opts?.retryLabel,
      };
      setToasts((prev) => [...prev.slice(-3), item]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, opts?.timeout ?? 4500);
    },
    [],
  );

  const value = useMemo<ToastContextValue>(
    () => ({
      push,
      pushError: (m, o) => push(m, 'error', o),
      pushWarning: (m, o) => push(m, 'warning', o),
      pushSuccess: (m, o) => push(m, 'success', o),
      pushInfo: (m, o) => push(m, 'info', o),
      dismiss,
    }),
    [push, dismiss],
  );

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="toast toast-end z-[100]">
        {toasts.map((t) => (
          <div
            key={t.id}
            role={t.kind === 'error' ? 'alert' : 'status'}
            className={`alert ${ALERT_CLASS[t.kind]} max-w-xs text-start shadow-lg`}
          >
            <span className="flex-1">{t.message}</span>
            {t.onRetry && (
              <button
                type="button"
                className="btn btn-xs"
                onClick={() => {
                  dismiss(t.id);
                  t.onRetry?.();
                }}
              >
                {t.retryLabel ?? strings.common.retry}
              </button>
            )}
            <button
              type="button"
              className="btn btn-square btn-ghost btn-xs"
              aria-label={strings.common.close}
              onClick={() => dismiss(t.id)}
            >
              <X aria-hidden="true" className="size-4" />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastContextValue {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast must be used within ToastProvider');
  return ctx;
}
