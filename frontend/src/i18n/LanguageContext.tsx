import { useCallback, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { api } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { loadUiPreferences, saveUiPreferences } from '../config';
import { setShopCurrency } from '../utils/format';
import { ar } from './ar';
import { LanguageContext } from './context';
import type { LanguageContextValue } from './context';
import { en } from './en';
import type { Language, Strings } from './types';

const DICTIONARIES: Record<Language, Strings> = { ar, en };

function initialLanguage(): Language {
  try {
    return loadUiPreferences().language;
  } catch {
    return 'ar';
  }
}

export function LanguageProvider({ children }: { children: ReactNode }) {
  const [lang, setLang] = useState<Language>(initialLanguage);
  const [currency, setCurrencyState] = useState<string>('SYP');
  const dir = lang === 'ar' ? 'rtl' : 'ltr';

  const { user } = useAuth();
  const loggedIn = !!user;

  // Settings need a token: load them (again) once the user is logged in.
  useEffect(() => {
    if (!loggedIn) return;
    let live = true;
    api
      .settingsMap()
      .then((map) => {
        if (!live) return;
        if (map.currency) {
          setCurrencyState(map.currency);
          setShopCurrency(map.currency);
        }
      })
      .catch(() => {
        /* storage/backend unavailable — default applies */
      });
    return () => {
      live = false;
    };
  }, [loggedIn]);

  useEffect(() => {
    document.documentElement.lang = lang;
    document.documentElement.dir = dir;
    try {
      const current = loadUiPreferences();
      if (current.language !== lang) {
        saveUiPreferences({ ...current, language: lang });
      }
    } catch {
      /* storage unavailable — language still applies for this session */
    }
  }, [lang, dir]);

  const setLanguage = useCallback((next: Language) => setLang(next), []);
  const toggleLanguage = useCallback(
    () => setLang((current) => (current === 'ar' ? 'en' : 'ar')),
    [],
  );
  const setCurrency = useCallback((next: string) => {
    setCurrencyState(next);
    setShopCurrency(next);
  }, []);

  const value = useMemo<LanguageContextValue>(
    () => ({ lang, t: DICTIONARIES[lang], dir, currency, setLanguage, toggleLanguage, setCurrency }),
    [lang, dir, currency, setLanguage, toggleLanguage, setCurrency],
  );

  return <LanguageContext.Provider value={value}>{children}</LanguageContext.Provider>;
}
