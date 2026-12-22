import { useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { needsStaffAcknowledgment, restoreApplyInput } from '../utils/candidate';
import { rememberRestored } from '../utils/restoredNotice';
import CandidateSummary from './CandidateSummary';
import CopyTime from './CopyTime';
import type { Candidate } from './CandidateSummary';
import DailyCopiesList from './DailyCopiesList';
import { useBackupStatus } from './useBackupStatus';
import { useBanner } from './useBanner';
import { useToast } from './useToast';
import { Button, Modal, Panel } from './ui';

/**
 * Owner only: save a backup file, restore one from a file, or restore one of the daily copies.
 * Both ways of restoring show what the backup holds first. Restoring replaces everything and signs everyone out.
 */
export default function BackupPanel() {
  const { t } = useLanguage();
  const { formatError } = useFormat();
  const { refreshStatus } = useAuth();
  const { showError, clearError } = useBanner();
  const { notify } = useToast();
  const [working, setWorking] = useState<'backup' | 'file' | 'copy' | 'apply' | 'location' | null>(null);
  // The backup the owner picked, waiting for a yes or a no.
  const [candidate, setCandidate] = useState<Candidate | null>(null);
  // The owner ticked "I understand these staff access changes" for this candidate.
  const [staffAcknowledged, setStaffAcknowledged] = useState(false);

  const location = useLoad(api.backupLocationGet, null);
  const { status, folderChanged } = useBackupStatus();

  // The reminder above the page can choose the folder too: read its path again when one appears.
  const secondFolder = status?.second_folder;
  const seenSecondFolder = useRef(secondFolder);
  const { reload: reloadLocation } = location;
  useEffect(() => {
    if (secondFolder === true && seenSecondFolder.current === false) void reloadLocation();
    seenSecondFolder.current = secondFolder;
  }, [secondFolder, reloadLocation]);

  async function handleLocation(clear: boolean) {
    setWorking('location');
    clearError();
    try {
      const chosen = await api.backupLocationSet({ clear });
      location.reload();
      // With no folder back and nothing removed, the owner closed the dialog.
      if (clear || chosen !== null) folderChanged();
    } catch (err) {
      showError(formatError(err));
    } finally {
      setWorking(null);
    }
  }

  async function handleBackup() {
    setWorking('backup');
    clearError();
    try {
      const result = await api.backupCreate();
      // The file went to a place outside the app (a USB stick), so a popup says where. null: the owner closed the save dialog.
      if (result !== null) notify(t.backup.saved, result.path);
    } catch (err) {
      showError(formatError(err));
    } finally {
      setWorking(null);
    }
  }

  // `dailyCopy` is a daily copy's name; without it Rust opens the file dialog.
  async function handlePrepare(dailyCopy?: string) {
    setWorking(dailyCopy === undefined ? 'file' : 'copy');
    clearError();
    try {
      // null: the owner closed the file dialog, so the modal stays closed.
      setStaffAcknowledged(false);
      setCandidate(await api.restorePrepare(dailyCopy === undefined ? {} : { daily_copy: dailyCopy }));
    } catch (err) {
      showError(formatError(err));
    } finally {
      setWorking(null);
    }
  }

  function discardCandidate(picked: Candidate) {
    setCandidate(null);
    // If this fails the choice simply expires on its own.
    void api.candidateDiscard(picked.candidate_id).catch(() => {});
  }

  async function handleApply(picked: Candidate) {
    const input = restoreApplyInput(picked, staffAcknowledged);
    if (input === null) return;
    setWorking('apply');
    clearError();
    try {
      await api.restoreApply(input);
    } catch (err) {
      showError(formatError(err));
      discardCandidate(picked);
      setWorking(null);
      return;
    }
    // The login screen shows "Restored to …" once, with this backup's date on the restored shop's clock.
    if (picked.backup_created_at !== null) rememberRestored(picked.backup_created_at, picked.time_zone);
    setCandidate(null);
    setWorking(null);
    // The data set is new and every session is gone: this lands on the login screen.
    await refreshStatus();
  }

  return (
    <>
      <Panel title={t.backup.title}>
        <p className="text-sm opacity-70">{t.backup.hint}</p>
        <div className="card-actions items-center">
          <Button className="btn-primary" loading={working === 'backup'} disabled={working !== null} onClick={() => void handleBackup()}>
            {t.backup.backupNow}
          </Button>
          <Button loading={working === 'file'} disabled={working !== null} onClick={() => void handlePrepare()}>
            {t.backup.restore}
          </Button>
        </div>
        <div className="divider my-0" />
        <div>
          <p className="font-medium">{t.backup.secondLocation}</p>
          {location.error ? <p role="alert">{location.error}</p> : (
            <p className="text-sm break-all" dir={location.data ? 'ltr' : undefined}>
              {location.loading ? t.common.loading : location.data ?? t.backup.noSecondLocation}
            </p>
          )}
          {status !== null && (
            <div className="mt-2 text-sm opacity-70">
              <p>{t.backup.lastCopy}: <CopyTime at={status.last_copy_at} /></p>
              {status.second_folder && <p>{t.backup.lastSecondCopy}: <CopyTime at={status.second_copy_at} /></p>}
            </div>
          )}
          <div className="card-actions mt-2">
            <Button loading={working === 'location'} disabled={working !== null} onClick={() => void handleLocation(false)}>
              {t.backup.chooseLocation}
            </Button>
            {location.data !== null && (
              <Button disabled={working !== null} onClick={() => void handleLocation(true)}>{t.backup.clearLocation}</Button>
            )}
          </div>
        </div>
        <div className="divider my-0" />
        <div>
          <DailyCopiesList disabled={working !== null} onPick={(name) => void handlePrepare(name)} />
        </div>
      </Panel>

      {candidate !== null && (
        <Modal
          title={t.backup.restoreTitle}
          onClose={() => {
            if (working !== 'apply') discardCandidate(candidate);
          }}
          className="max-w-md"
          actions={
            <>
              <button type="button" className="btn btn-sm" disabled={working === 'apply'} onClick={() => discardCandidate(candidate)}>
                {t.common.cancel}
              </button>
              <Button
                className="btn-error btn-sm"
                loading={working === 'apply'}
                disabled={restoreApplyInput(candidate, staffAcknowledged) === null}
                onClick={() => void handleApply(candidate)}
              >
                {t.backup.confirmRestore}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-3 py-2 text-sm">
            <CandidateSummary candidate={candidate} />
            {needsStaffAcknowledgment(candidate) && (
              <label className="label gap-2 whitespace-normal text-base-content">
                <input
                  type="checkbox"
                  className="checkbox checkbox-sm"
                  checked={staffAcknowledged}
                  disabled={working === 'apply'}
                  onChange={(event) => setStaffAcknowledged(event.target.checked)}
                />
                <span>{t.candidate.confirmStaffChanges}</span>
              </label>
            )}
            <div role="alert" className="alert alert-error alert-soft">
              <span>{t.backup.warning}</span>
            </div>
          </div>
        </Modal>
      )}
    </>
  );
}
