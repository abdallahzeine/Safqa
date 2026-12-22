import { createContext, useContext } from 'react';
import type { BackupStatus } from '../api/contracts';

/** What the owner knows about the automatic copies. `BackupStatusProvider` holds it. */
export interface BackupStatusValue {
  /** The last answer, or `null` before there is one (and always for a cashier). */
  status: BackupStatus | null;
  /** The owner pressed "remind me later" since signing in. */
  dismissed: boolean;
  remindLater: () => void;
  reload: () => void;
  /** After the second folder is chosen or removed: reads now, and again once the first copy had time to arrive. */
  folderChanged: () => void;
}

export const BackupStatusContext = createContext<BackupStatusValue | null>(null);

export function useBackupStatus(): BackupStatusValue {
  const ctx = useContext(BackupStatusContext);
  if (!ctx) throw new Error('useBackupStatus must be used within BackupStatusProvider');
  return ctx;
}
