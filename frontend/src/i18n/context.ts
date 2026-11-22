import { createContext } from 'react';
import type { Language, Strings } from './types';

export interface LanguageContextValue {
  lang: Language;
  t: Strings;
  dir: 'rtl' | 'ltr';
  currency: string;
  setLanguage: (lang: Language) => void;
  toggleLanguage: () => void;
  setCurrency: (currency: string) => void;
}

export const LanguageContext = createContext<LanguageContextValue | null>(null);
