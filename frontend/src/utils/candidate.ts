// What a chosen old-data file or backup file reports about itself (the `candidate` Rust sends).

/**
 * What Rust counts in a chosen file. An old shop database has one count per table;
 * a backup has exactly `products`, `sales`, `open_debts` and `users`.
 */
export const CANDIDATE_COUNT_KEYS = [
  'users',
  'user_profiles',
  'products',
  'product_variants',
  'sales',
  'sale_items',
  'debts',
  'open_debts',
  'debt_payments',
  'sale_payments',
  'register_sessions',
  'register_movements',
  'audit_log',
  'settings',
] as const

export type CandidateCountKey = (typeof CANDIDATE_COUNT_KEYS)[number]

/** The known problems Rust can find in the old data. Each one has a plain sentence in the translations. */
export const CANDIDATE_WARNING_CODES = [
  'active_product_without_sellable_variant',
  'historical_null_variant',
  'historical_cancelled_sale_debt_status',
  'historical_receipt_snapshot_difference',
  'blank_customer_query_gap',
  'historical_sale_balance_disagreement',
  'historical_status_balance_disagreement',
  'historical_payment_balance_disagreement',
  'customer_lower_asymmetry',
  'historical_saved_register_summary_difference',
  'historical_audit_entity_absent',
  'unusable_password',
  'unsupported_password_encoding',
  'unrecognized_setting_preserved',
  'invalid_setting_preserved',
] as const

export type CandidateWarningCode = (typeof CANDIDATE_WARNING_CODES)[number]

export interface WarningGroup {
  /** What Rust sent. Not always one of `CANDIDATE_WARNING_CODES` (a newer Rust may add more). */
  code: string
  /** How many records have this problem. */
  count: number
}

/** One line per kind of warning with how many there are, in the order they first appear. */
export function groupWarnings(anomalies: readonly { code: string }[]): WarningGroup[] {
  const groups = new Map<string, number>()
  for (const { code } of anomalies) groups.set(code, (groups.get(code) ?? 0) + 1)
  return [...groups].map(([code, count]) => ({ code, count }))
}

/** The translation for a known code, with localized text for any future code. */
export function labelFor(table: Readonly<Record<string, string>>, key: string, fallback: string): string {
  return Object.hasOwn(table, key) ? table[key] : fallback
}

type StaffChanges = { staff_changes?: readonly unknown[] | null }

/** True when the restore preview lists staff whose access the restore would change. */
export function needsStaffAcknowledgment(candidate: StaffChanges): boolean {
  return (candidate.staff_changes?.length ?? 0) > 0
}

/**
 * What to send to `restore_apply` from the backup panel. When staff access would change, Rust
 * refuses unless the owner acknowledged it, so this is null until the owner has ticked the box.
 */
export function restoreApplyInput<Id>(
  candidate: StaffChanges & { candidate_id: Id },
  acknowledged: boolean,
): { candidate_id: Id; confirm_staff_changes?: true } | null {
  if (!needsStaffAcknowledgment(candidate)) return { candidate_id: candidate.candidate_id }
  return acknowledged ? { candidate_id: candidate.candidate_id, confirm_staff_changes: true } : null
}
