import type { ReactNode } from 'react';
import { useLanguage } from '../i18n/useLanguage';
import { BannerStack } from './Banner';

/** The centred card the first-run and recovery screens sit in, with a language button (nobody is signed in yet). */
export default function BootCard({
  title,
  showLanguageSwitch = true,
  children,
}: {
  title: string;
  showLanguageSwitch?: boolean;
  children: ReactNode;
}) {
  const { lang, t, toggleLanguage } = useLanguage();
  return (
    <div className="flex min-h-screen items-center justify-center p-4">
      <div className="card w-full max-w-md bg-base-200">
        <div className="card-body">
          <div className="flex items-start justify-between gap-3">
            <h1 className="card-title">{title}</h1>
            {showLanguageSwitch && (
              <button type="button" className="btn btn-sm btn-ghost" onClick={toggleLanguage}>
                {lang === 'ar' ? t.shell.switchToEnglish : t.shell.switchToArabic}
              </button>
            )}
          </div>
          <BannerStack className="" />
          {children}
        </div>
      </div>
    </div>
  );
}
