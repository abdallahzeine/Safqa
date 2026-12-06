import { apiErrorCode, errorMessage } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useLanguage } from '../i18n/useLanguage';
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

  const code = apiErrorCode(failure.error);
  const missing = code === 'printer_missing';
  const canRetry = missing || code === 'print_failed';
  const message = missing ? t.printing.printerMissing
    : canRetry ? t.printing.printFailed
      : errorMessage(failure.error, t);

  return (
    <Banner kind="warning" onClose={dismissFailure}>
      <span className="flex flex-wrap items-center gap-2">
        <span>{message}{canRetry && failure.input.kind === 'receipt' ? ` ${t.printing.saleSaved}` : ''}</span>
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
