/** Backend codes (status, method, role, kind) → daisyUI badge tone. One map for the whole app. */
const TONE: Record<string, string> = {
  paid: 'badge-success',
  settled: 'badge-success',
  active: 'badge-success',
  payment: 'badge-success',
  cash_in: 'badge-success',
  partial: 'badge-warning',
  open: 'badge-warning',
  debt: 'badge-secondary',
  later: 'badge-secondary',
  part: 'badge-warning',
  paid_off: 'badge-success',
  debt_payment: 'badge-secondary',
  cancelled: 'badge-error',
  cash_out: 'badge-error',
  admin: 'badge-primary',
  sale: 'badge-primary',
  cash: 'badge-primary',
  card: 'badge-accent',
};

/** Backend may send `cancelled` or `CANCELLED` — compare case-insensitively. */
export function isCancelledStatus(status: string | null | undefined): boolean {
  return typeof status === 'string' && status.toLowerCase() === 'cancelled';
}

export function badgeClass(code: string | null | undefined): string {
  return `badge badge-soft ${TONE[(code ?? '').toLowerCase()] ?? 'badge-ghost'}`;
}
