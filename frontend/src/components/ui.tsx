/**
 * Shared daisyUI building blocks. Each one is a thin wrapper over a daisyUI
 * component so pages compose elements instead of re-typing class soup.
 */
import { useEffect, useId, useRef } from 'react';
import type { ButtonHTMLAttributes, ReactNode } from 'react';
import { Minus, Plus } from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import { badgeClass } from '../utils/status';

/**
 * A keyboard shortcut hint drawn with daisyUI kbd keys. Key names are never translated:
 * pass them as printed on a keyboard ("F2", "Enter", "Esc", "Ctrl"). A combo is an
 * array, one kbd per key. Decorative: the button carries aria-keyshortcuts.
 */
export function KeyHint({ keys }: { keys: string | readonly string[] }) {
  const list = typeof keys === 'string' ? [keys] : keys;
  return (
    <span dir="ltr" aria-hidden="true" className="inline-flex items-center gap-0.5 align-middle">
      {list.map((key, index) => (
        <span key={index} className="inline-flex items-center gap-0.5">
          {index > 0 && <span className="text-xs opacity-70">+</span>}
          <kbd className="kbd kbd-sm">{key}</kbd>
        </span>
      ))}
    </span>
  );
}

export function LoadingBlock({ rows = 5 }: { rows?: number }) {
  const { t } = useLanguage();
  return (
    <div className="flex flex-col gap-3" aria-busy="true" aria-label={t.common.loading}>
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} className="skeleton h-12 w-full" />
      ))}
    </div>
  );
}

export function EmptyBox({ message }: { message: string }) {
  return <p className="px-4 py-10 text-center opacity-60">{message}</p>;
}

export function ErrorAlert({ message, onRetry }: { message: string; onRetry?: () => void }) {
  const { t } = useLanguage();
  return (
    <div role="alert" className="alert alert-error alert-soft">
      <span>{message}</span>
      {onRetry && (
        <button type="button" className="btn btn-sm" onClick={onRetry}>
          {t.common.retry}
        </button>
      )}
    </div>
  );
}

/** Loading → error → empty → content, the one async state switch. */
export function Async({
  loading,
  error,
  onRetry,
  empty = false,
  emptyText = '',
  emptyAction,
  rows = 5,
  children,
}: {
  loading: boolean;
  error: string | null;
  onRetry?: () => void;
  empty?: boolean;
  emptyText?: string;
  /** Shown under the empty text: what the person can do about it. */
  emptyAction?: ReactNode;
  rows?: number;
  children: ReactNode;
}) {
  if (loading) return <LoadingBlock rows={rows} />;
  if (error) return <ErrorAlert message={error} onRetry={onRetry} />;
  if (empty) {
    return (
      <>
        <EmptyBox message={emptyText} />
        {emptyAction && <div className="text-center">{emptyAction}</div>}
      </>
    );
  }
  return <>{children}</>;
}

export function Button({
  loading = false,
  className = '',
  disabled,
  children,
  type = 'button',
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { loading?: boolean }) {
  return (
    <button type={type} className={`btn ${className}`} disabled={disabled || loading} {...rest}>
      {loading && <span className="loading loading-spinner loading-xs" />}
      {children}
    </button>
  );
}

export function Field({
  label,
  hint,
  className = '',
  children,
}: {
  label: ReactNode;
  hint?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <fieldset className={`fieldset ${className}`}>
      <legend className="fieldset-legend">{label}</legend>
      {children}
      {hint && <p className="label">{hint}</p>}
    </fieldset>
  );
}

/** Single-choice button group: native radios styled as joined daisyUI buttons. A null `value` leaves every button unchosen. */
export function Choice<T extends string>({
  value,
  options,
  onChange,
  className = '',
  itemClass = 'btn-sm',
}: {
  value: T | null;
  options: { id: T; label: string }[];
  onChange: (id: T) => void;
  className?: string;
  itemClass?: string;
}) {
  const name = useId();
  return (
    <div className={`join ${className}`}>
      {options.map((o) => (
        <input
          key={o.id}
          type="radio"
          name={name}
          aria-label={o.label}
          className={`btn join-item ${itemClass}`}
          checked={value === o.id}
          onChange={() => onChange(o.id)}
        />
      ))}
    </div>
  );
}

/** Mounted = open. Render it conditionally; Esc, backdrop click and close() all call onClose. */
export function Modal({
  title,
  onClose,
  actions,
  className = '',
  children,
}: {
  title: ReactNode;
  onClose: () => void;
  actions?: ReactNode;
  className?: string;
  children?: ReactNode;
}) {
  const { t } = useLanguage();
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
  }, []);
  return (
    <dialog ref={ref} className="modal" onClose={onClose}>
      <div className={`modal-box ${className}`}>
        <h3 className="flex items-center justify-between gap-3 text-lg font-bold">{title}</h3>
        {children}
        {actions && <div className="modal-action">{actions}</div>}
      </div>
      <form method="dialog" noValidate className="modal-backdrop">
        <button>{t.common.close}</button>
      </form>
    </dialog>
  );
}

export function Panel({
  title,
  actions,
  className = '',
  children,
}: {
  title?: ReactNode;
  actions?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <section className={`card bg-base-200 ${className}`}>
      <div className="card-body">
        {(title || actions) && (
          <div className="flex flex-wrap items-center justify-between gap-3">
            {title && <h2 className="card-title">{title}</h2>}
            {actions}
          </div>
        )}
        {children}
      </div>
    </section>
  );
}

export function PageHeader({ title, desc, actions }: { title: string; desc?: string; actions?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-4">
      <div>
        <h1 className="text-2xl font-bold">{title}</h1>
        {desc && <p className="text-sm opacity-70">{desc}</p>}
      </div>
      {actions && <div className="flex flex-wrap gap-2">{actions}</div>}
    </div>
  );
}

export function Stats({ children }: { children: ReactNode }) {
  return (
    <div className="stats block w-full overflow-hidden bg-base-200">
      <div className="-ms-px -mt-px flex flex-wrap">{children}</div>
    </div>
  );
}

export function Stat({
  title,
  value,
  desc,
  tone = '',
}: {
  title: string;
  value: ReactNode;
  desc?: ReactNode;
  tone?: string;
}) {
  return (
    <div className="stat w-auto flex-1 px-4 border-0 border-s border-t border-dashed border-base-content/10">
      <div className="stat-title">{title}</div>
      <div className={`stat-value text-2xl tabular-nums ${tone}`}>{value}</div>
      {desc && <div className="stat-desc">{desc}</div>}
    </div>
  );
}

export function Badge({
  code,
  className = 'badge-sm',
  children,
}: {
  code: string | null | undefined;
  className?: string;
  children: ReactNode;
}) {
  return <span className={`${badgeClass(code)} ${className}`}>{children}</span>;
}

/** Label / value line for detail views. */
export function Row({ label, children, className = '' }: { label: ReactNode; children: ReactNode; className?: string }) {
  return (
    <div className={`flex justify-between gap-3 ${className}`}>
      <span className="opacity-70">{label}</span>
      <span className="font-bold">{children}</span>
    </div>
  );
}

export function TableBox({ children }: { children: ReactNode }) {
  return (
    <div className="card card-border bg-base-100 overflow-x-auto">{children}</div>
  );
}

/** − qty + stepper. `children` replaces the read-only count (e.g. an editable input). */
export function QtyStepper({
  label,
  value,
  onStep,
  children,
}: {
  label: string;
  value: number;
  onStep: (delta: 1 | -1) => void;
  children?: ReactNode;
}) {
  const { t } = useLanguage();
  const btn = 'btn btn-square btn-lg shrink-0';
  const step = (delta: 1 | -1) => (e: React.MouseEvent) => {
    e.stopPropagation();
    onStep(delta);
  };
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <button type="button" className={btn} aria-label={`${t.common.delete} ${label}`} disabled={value === 0} onClick={step(-1)}>
        <Minus aria-hidden="true" className="size-4" />
      </button>
      {children ?? (
        <span
          aria-live="polite"
          aria-label={`${t.forms.quantity} ${label}`}
          className="badge badge-lg badge-ghost min-w-8 justify-center font-bold tabular-nums select-none"
        >
          {value}
        </span>
      )}
      <button type="button" className={btn} aria-label={`${t.common.add} ${label}`} onClick={step(1)}>
        <Plus aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}
