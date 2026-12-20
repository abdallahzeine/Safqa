import { useState } from 'react';
import { api, apiErrorCode } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import BootCard from '../components/BootCard';
import CandidateConfirm from '../components/CandidateConfirm';
import type { Candidate } from '../components/CandidateSummary';
import DailyCopiesList from '../components/DailyCopiesList';
import FailureLogList from '../components/FailureLogList';
import { useBanner } from '../components/useBanner';
import { Button } from '../components/ui';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { rememberRestored } from '../utils/restoredNotice';

/** Shown when the shop data cannot be opened: say why in plain words, then retry or restore a backup. */
export default function RecoveryPage() {
  const { t, lang } = useLanguage();
  const { formatError } = useFormat();
  const { status, refreshStatus } = useAuth();
  const { showError, clearError } = useBanner();
  const [working, setWorking] = useState<'retry' | 'file' | 'copy' | null>(null);
  const [stillBroken, setStillBroken] = useState(false);
  const [showFailures, setShowFailures] = useState(false);
  // The backup the owner picked, waiting for an owner's name and password.
  const [candidate, setCandidate] = useState<Candidate | null>(null);

  // An unreadable status (the call itself failed) is shown as a storage problem.
  const reason = status?.state === 'recovery' ? status.reason : 'storage_error';
  const message = t.recovery[reason] ?? t.recovery.generic;

  async function handleRetry() {
    setWorking('retry');
    setStillBroken(false);
    clearError();
    try {
      await api.recoveryRetry().catch((err) => showError(formatError(err)));
      const next = await refreshStatus();
      // Still not open: the screen stays, so say that the try did not help.
      setStillBroken(next.state !== 'ready' && next.state !== 'first_run');
    } finally {
      setWorking(null);
    }
  }

  async function handlePrepare(dailyCopy?: string) {
    setWorking(dailyCopy === undefined ? 'file' : 'copy');
    setStillBroken(false);
    clearError();
    try {
      // null: the owner closed the file dialog. Nothing to do.
      setCandidate(await api.restorePrepare(dailyCopy === undefined ? { language: lang } : { daily_copy: dailyCopy }));
    } catch (err) {
      showError(formatError(err));
    } finally {
      setWorking(null);
    }
  }

  function cancelRestore(picked: Candidate) {
    setCandidate(null);
    // If this fails the choice simply expires on its own.
    void api.candidateDiscard(picked.candidate_id).catch(() => {});
  }

  async function handleRestore(picked: Candidate, login: { username: string; password: string }) {
    clearError();
    try {
      await api.restoreApply({ candidate_id: picked.candidate_id, ...login });
      if (picked.backup_created_at !== null) rememberRestored(picked.backup_created_at, picked.time_zone);
    } catch (err) {
      const code = apiErrorCode(err);
      if (code === 'invalid_credentials' || code === 'validation') return code;
      showError(formatError(err));
    }
    await refreshStatus();
    setCandidate(null);
  }

  if (candidate !== null) {
    return (
      <BootCard title={t.backup.restoreTitle}>
        <CandidateConfirm
          candidate={candidate}
          hint={t.recovery.ownerHint}
          notes={
            <div role="alert" className="alert alert-error alert-soft">
              <span>{t.backup.warning}</span>
            </div>
          }
          confirmLabel={t.recovery.confirmRestore}
          confirmClass="btn-error"
          onConfirm={(login) => handleRestore(candidate, login)}
          onCancel={() => cancelRestore(candidate)}
        />
      </BootCard>
    );
  }

  return (
    <BootCard title={t.recovery.title}>
      <div role="alert" className="alert alert-warning alert-soft">
        <span>{message}</span>
      </div>
      {stillBroken && <p role="status" className="text-sm text-error">{t.recovery.stillBroken}</p>}
      <Button className="btn-primary self-start" loading={working === 'retry'} disabled={working !== null} onClick={() => void handleRetry()}>
        {t.recovery.tryAgain}
      </Button>
      <div className="max-h-72 overflow-y-auto p-1" aria-busy={working === 'copy'}>
        <DailyCopiesList disabled={working !== null} onPick={(name) => void handlePrepare(name)} />
      </div>
      <Button className="self-start" loading={working === 'file'} disabled={working !== null} onClick={() => void handlePrepare()}>
        {t.recovery.restoreUsb}
      </Button>
      <details className="collapse collapse-arrow border border-base-300" open={showFailures} onToggle={(e) => setShowFailures(e.currentTarget.open)}>
        <summary className="collapse-title font-medium">{showFailures ? t.failureLog.hide : t.failureLog.show}</summary>
        <div className="collapse-content">
          <div className="max-h-72 overflow-y-auto">{showFailures && <FailureLogList />}</div>
        </div>
      </details>
    </BootCard>
  );
}
