import { useState } from 'react';
import { api } from '../api/client';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { backupReminder } from '../utils/backupStatus';
import { useBackupStatus } from './useBackupStatus';
import { useBanner } from './useBanner';
import { useToast } from './useToast';
import { Button } from './ui';

/** Above every page, for the owner, until a second folder is chosen. It never covers or blocks anything. */
export default function BackupReminder() {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const { showError, clearError } = useBanner();
  const { notify } = useToast();
  const { status, dismissed, remindLater, folderChanged } = useBackupStatus();
  const [choosing, setChoosing] = useState(false);

  if (!backupReminder(status, dismissed)) return null;

  async function chooseFolder() {
    setChoosing(true);
    clearError();
    try {
      // null: the owner closed the folder dialog.
      if ((await api.backupLocationSet({ clear: false })) !== null) {
        notify(t.backup.locationChosen);
        folderChanged();
      }
    } catch (err) {
      showError(formatError(err));
    } finally {
      setChoosing(false);
    }
  }

  return (
    <div role="status" className="alert alert-warning alert-soft alert-vertical sm:alert-horizontal mb-4">
      <span>{t.backup.onlyThisPc}</span>
      <div className="flex flex-wrap gap-2">
        <Button className="btn-primary btn-sm" loading={choosing} onClick={() => void chooseFolder()}>
          {t.backup.chooseLocation}
        </Button>
        <Button className="btn-ghost btn-sm" disabled={choosing} onClick={remindLater}>
          {t.backup.remindLater}
        </Button>
      </div>
    </div>
  );
}
