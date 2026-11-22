/**
 * Shared daisyUI building blocks. Each one is a thin wrapper over a daisyUI
 * component so pages compose elements instead of re-typing class soup.
 */
import { useEffect, useId, useRef } from 'react';
import type { ButtonHTMLAttributes, ReactNode } from 'react';
import { Minus, Plus } from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import type { Period, Preset } from '../utils/period';
import { badgeClass } from '../utils/status';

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
  rows = 5,
  children,
}: {
  loading: boolean;
  error: string | null;
  onRetry?: () => void;
  empty?: boolean;
  emptyText?: string;
  rows?: number;
  children: ReactNode;
}) {
  if (loading) return <LoadingBlock rows={rows} />;
  if (error) return <ErrorAlert message={error} onRetry={onRetry} />;
  if (empty) return <EmptyBox message={emptyText} />;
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

/** Single-choice button group: native radios styled as joined daisyUI buttons. */
export function Choice<T extends string>({
  value,
  options,
  onChange,
  className = '',
  itemClass = 'btn-sm',
}: {
  value: T;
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

/** Period presets + custom date range, shared by History, Payments and Reports. */
export function PeriodFilter({
  value,
  onChange,
  notice,
}: {
  value: Period;
  onChange: (next: Period) => void;
  notice?: string;
}) {
  const { t } = useLanguage();
  const presets: { id: Preset; label: string }[] = [
    { id: 'today', label: t.presets.today },
    { id: 'this_week', label: t.presets.thisWeek },
    { id: 'this_month', label: t.presets.thisMonth },
    { id: 'allTime', label: t.presets.allTime },
    { id: 'custom', label: t.presets.custom },
  ];
  return (
    <div className="flex flex-wrap items-end gap-4">
      <Field label={t.reports.period}>
        <Choice value={value.preset} options={presets} onChange={(preset) => onChange({ ...value, preset })} className="flex-wrap" />
      </Field>
      {value.preset === 'custom' && (
        <>
          <Field label={t.forms.fromDate}>
            <input type="date" className="input input-sm" value={value.from} onChange={(e) => onChange({ ...value, from: e.target.value })} />
          </Field>
          <Field label={t.forms.toDate}>
            <input type="date" className="input input-sm" value={value.to} onChange={(e) => onChange({ ...value, to: e.target.value })} />
          </Field>
          {notice && !value.from && !value.to && <p className="w-full text-xs opacity-60">{notice}</p>}
        </>
      )}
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
      <form method="dialog" className="modal-backdrop">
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
  return <div className="stats stats-vertical w-full bg-base-200 md:stats-horizontal">{children}</div>;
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
    <div className="stat">
      <div className="stat-title">{title}</div>
      <div className={`stat-value text-2xl ${tone}`}>{value}</div>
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
    <div className="overflow-x-auto rounded-box border border-base-content/5 bg-base-100">{children}</div>
  );
}

/** − qty + stepper. `children` replaces the read-only count (e.g. an editable input). */
export function QtyStepper({
  label,
  value,
  onStep,
  small = false,
  children,
}: {
  label: string;
  value: number;
  onStep: (delta: 1 | -1) => void;
  small?: boolean;
  children?: ReactNode;
}) {
  const { t } = useLanguage();
  const btn = `btn btn-square join-item ${small ? 'btn-xs' : 'btn-sm'}`;
  const icon = small ? 'size-3' : 'size-4';
  const step = (delta: 1 | -1) => (e: React.MouseEvent) => {
    e.stopPropagation();
    onStep(delta);
  };
  return (
    <div className="join">
      <button type="button" className={btn} aria-label={`${t.common.delete} ${label}`} disabled={value === 0} onClick={step(-1)}>
        <Minus aria-hidden="true" className={icon} />
      </button>
      {children ?? (
        <span
          aria-live="polite"
          aria-label={`${t.forms.quantity} ${label}`}
          className={`input join-item w-10 justify-center px-0 font-bold select-none ${small ? 'input-xs' : 'input-sm'}`}
        >
          {value}
        </span>
      )}
      <button type="button" className={btn} aria-label={`${t.common.add} ${label}`} onClick={step(1)}>
        <Plus aria-hidden="true" className={icon} />
      </button>
    </div>
  );
}
