import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { api } from '../api/client';
import type { BackupStatus } from '../api/contracts';
import type { PageId } from '../i18n/types';
import { BackupStatusContext, type BackupStatusValue } from './useBackupStatus';

// The core copies to a newly chosen folder in the background.
const FIRST_COPY_MS = 5_000;

/**
 * Asks for the owner's backup status after sign-in and whenever the open page changes. A failed read
 * keeps the last answer and says nothing: backups must never get in the way of selling.
 */
export function BackupStatusProvider({ owner, page, children }: { owner: boolean; page: PageId; children: ReactNode }) {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const latest = useRef(0);
  const followUp = useRef<number | undefined>(undefined);

  const reload = useCallback(() => {
    if (!owner) return;
    const request = ++latest.current;
    void api.backupStatus().then((answer) => {
      if (request === latest.current) setStatus(answer);
    }, () => undefined);
  }, [owner]);

  useEffect(() => reload(), [reload, page]);
  useEffect(() => () => window.clearTimeout(followUp.current), []);

  const folderChanged = useCallback(() => {
    reload();
    window.clearTimeout(followUp.current);
    followUp.current = window.setTimeout(reload, FIRST_COPY_MS);
  }, [reload]);

  const remindLater = useCallback(() => setDismissed(true), []);

  const value = useMemo<BackupStatusValue>(
    () => ({ status, dismissed, remindLater, reload, folderChanged }),
    [status, dismissed, remindLater, reload, folderChanged],
  );

  return <BackupStatusContext.Provider value={value}>{children}</BackupStatusContext.Provider>;
}
