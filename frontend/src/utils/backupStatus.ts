import type { BackupStatus, UtcMicros } from '../api/contracts'

/** Whether to remind the owner that the only copies are on this PC. A shop with no copy yet has nothing to lose. */
export function backupReminder(status: BackupStatus | null, dismissed: boolean): boolean {
  return status !== null && !status.second_folder && status.last_copy_at !== null && !dismissed
}

/** The copy to show the date of: the one in the second folder once there is such a folder. */
export function lastCopy(status: BackupStatus | null): { place: 'pc' | 'second'; at: UtcMicros | null } | null {
  if (status === null) return null
  return status.second_folder
    ? { place: 'second', at: status.second_copy_at }
    : { place: 'pc', at: status.last_copy_at }
}
