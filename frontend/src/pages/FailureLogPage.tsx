import FailureLogList from '../components/FailureLogList';
import { PageHeader } from '../components/ui';
import { useLanguage } from '../i18n/useLanguage';

export default function FailureLogPage() {
  const { t } = useLanguage();
  return (
    <div className="flex flex-col gap-4">
      <PageHeader title={t.nav.failureLog} />
      <FailureLogList />
    </div>
  );
}
