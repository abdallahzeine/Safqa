import { useAuth } from '../auth/AuthContext';
import { useLanguage } from '../i18n/useLanguage';
import { printFailureView } from '../utils/printFailure';
import { Banner } from './Banner';
import { Button } from './ui';
import type { PrinterSettingsLink, useDocumentPrint } from './useDocumentPrint';

export default function PrintWarning({
  printing,
  openPrinterSettings,
  retryDisabled,
}: PrinterSettingsLink & { printing: ReturnType<typeof useDocumentPrint>; retryDisabled?: boolean }) {
  const { t } = useLanguage();
  const { isAdmin } = useAuth();
  const { failure, print, dismissFailure } = printing;
  if (!failure) return null;

  const { text, canRetry, missing } = printFailureView(failure.error, failure.input.kind, t);

  return (
    <Banner kind="warning" onClose={dismissFailure}>
      <span className="flex flex-wrap items-center gap-2">
        <span>{text}</span>
        {canRetry && (
          <Button className="btn-sm" loading={printing.isPrinting(failure.input)} disabled={retryDisabled}
            onClick={() => void print(failure.input)}>
            {t.printing.tryAgain}
          </Button>
        )}
        {missing && isAdmin && (
          <button type="button" className="btn btn-sm" onClick={() => { dismissFailure(); openPrinterSettings(); }}>
            {t.nav.settings}
          </button>
        )}
      </span>
    </Banner>
  );
}
