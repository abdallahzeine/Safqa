import { listen } from '@tauri-apps/api/event';
import type { ToastValue } from '../components/useToast';
import type { PageId, Strings } from '../i18n/types';
import { dailyBackupWarningSchema } from './contracts';

export function subscribeToDailyBackupWarnings({ translations, notify, navigate }: {
  translations: () => Strings;
  notify: ToastValue['notify'];
  navigate: (page: PageId) => void;
}): () => void {
  let active = true;
  const subscription = listen<unknown>('safqa:daily-backup-warning', ({ payload }) => {
    if (!active) return;
    const warning = dailyBackupWarningSchema.safeParse(payload);
    if (!warning.success) return;

    const { failureLog } = translations();
    const title = 'secondary_code' in warning.data
      ? failureLog.secondaryFailed
      : 'code' in warning.data ? failureLog.backupFailed : failureLog.backupPruning;
    notify(title, undefined, {
      label: failureLog.open,
      onClick: () => { if (active) navigate('failureLog'); },
    });
  }).catch(() => undefined);

  return () => {
    if (!active) return;
    active = false;
    void subscription.then((unlisten) => unlisten?.()).catch(() => {});
  };
}
