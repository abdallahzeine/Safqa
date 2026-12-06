import { useCallback, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { loadLocalLanguage, loadUiPreferences, saveUiPreferences } from '../config';
import { pickLanguage } from '../settings/shopSettings';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { setShopCurrency } from '../utils/format';
import { ar } from './ar';
import { LanguageContext } from './context';
import type { LanguageContextValue } from './context';
import { en } from './en';
import type { Language, Strings } from './types';

const DICTIONARIES: Record<Language, Strings> = { ar, en };

export function LanguageProvider({ children }: { children: ReactNode }) {
  const { settings, loaded } = useShopSettings();
  // This PC's language choice wins over the shop's language.
  const [localChoice, setLocalChoice] = useState<Language | null>(loadLocalLanguage);
  const lang = pickLanguage(localChoice, loaded ? settings : null);
  const dir = lang === 'ar' ? 'rtl' : 'ltr';
  const currency = settings.currency;

  // formatMoney falls back to this when a caller passes no currency.
  useEffect(() => {
    setShopCurrency(currency);
  }, [currency]);

  useEffect(() => {
    document.documentElement.lang = lang;
    document.documentElement.dir = dir;
    document.title = DICTIONARIES[lang].appName;
  }, [lang, dir]);

  const setLanguage = useCallback((next: Language) => {
    setLocalChoice(next);
    saveUiPreferences({ ...loadUiPreferences(), language: next });
  }, []);
  const toggleLanguage = useCallback(
    () => setLanguage(lang === 'ar' ? 'en' : 'ar'),
    [lang, setLanguage],
  );

  const value = useMemo<LanguageContextValue>(
    () => ({ lang, t: DICTIONARIES[lang], dir, currency, setLanguage, toggleLanguage }),
    [lang, dir, currency, setLanguage, toggleLanguage],
  );

  return <LanguageContext.Provider value={value}>{children}</LanguageContext.Provider>;
}
