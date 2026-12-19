import { useState, type ReactNode } from 'react';
import { useLanguage } from '../i18n/useLanguage';
import { Button } from './ui';

/** A recovery code, shown once. Continue unlocks only after the owner says they wrote it down. */
export default function RecoveryCodeNotice({ code, intro, onDone }: { code: string; intro?: ReactNode; onDone: () => void }) {
  const { t } = useLanguage();
  const [written, setWritten] = useState(false);
  return (
    <div className="flex flex-col gap-3">
      {intro}
      <h2 className="text-base font-bold">{t.recoveryCode.title}</h2>
      <p className="text-sm">{t.recoveryCode.notice}</p>
      <div className="card card-sm bg-base-100">
        <div className="card-body">
          <output
            dir="ltr"
            aria-label={t.recoveryCode.label}
            className="text-center font-mono text-2xl font-bold tracking-widest select-all"
          >
            {code}
          </output>
        </div>
      </div>
      <label className="label gap-3 text-base-content">
        <input type="checkbox" className="checkbox" checked={written} onChange={(e) => setWritten(e.target.checked)} />
        {t.recoveryCode.confirm}
      </label>
      <Button className="btn-primary" disabled={!written} onClick={onDone}>
        {t.recoveryCode.continue}
      </Button>
    </div>
  );
}
