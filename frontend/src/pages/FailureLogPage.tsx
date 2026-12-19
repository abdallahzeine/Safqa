import FailureLogList from '../components/FailureLogList';
import { PageHeader, Panel } from '../components/ui';
import { useLanguage } from '../i18n/useLanguage';

export default function FailureLogPage() {
  const { t } = useLanguage();
  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t.nav.failureLog} />
      <Panel className="min-w-0">
        <FailureLogList />
      </Panel>
    </div>
  );
}
