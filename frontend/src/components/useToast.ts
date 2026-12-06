import { createContext, useContext } from 'react';

export interface ToastWarningAction {
  label: string;
  onClick: () => void;
}

export interface ToastValue {
  /** A newer popup replaces the one showing. Supply an action for an off-screen warning. */
  notify: (message: string, detail?: string, warningAction?: ToastWarningAction) => void;
}

export const ToastContext = createContext<ToastValue | null>(null);

export function useToast(): ToastValue {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast must be used within ToastProvider');
  return ctx;
}
