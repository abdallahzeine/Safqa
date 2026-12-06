/** UI-level preferences persisted in localStorage (Phase 1 foundation).
 *
 * Single JSON object under `safqa.ui`: sidebar state, language, and last
 * known viewport size. The pre-merge `safqa.lang` key is migrated once on
 * load and then removed. Window size is viewport memory only — a browser
 * page cannot resize the OS window.
 */

export type UiLanguage = 'ar' | 'en';

export interface WindowSize {
  width: number;
  height: number;
}

export interface UiPreferences {
  sidebarPinned: boolean;
  language: UiLanguage;
  windowSize: WindowSize;
}

const STORAGE_KEY = 'safqa.ui';
const LEGACY_LANG_KEY = 'safqa.lang';
const DEFAULTS: UiPreferences = {
  sidebarPinned: true,
  language: 'ar',
  windowSize: { width: 1280, height: 800 },
};

function isLanguage(value: unknown): value is UiLanguage {
  return value === 'ar' || value === 'en';
}

function isWindowSize(value: unknown): value is WindowSize {
  if (typeof value !== 'object' || value === null) return false;
  const { width, height } = value as Record<string, unknown>;
  return (
    typeof width === 'number' &&
    typeof height === 'number' &&
    Number.isFinite(width) &&
    Number.isFinite(height) &&
    width > 0 &&
    height > 0
  );
}

function readLegacyLanguage(): UiLanguage | null {
  try {
    const stored = localStorage.getItem(LEGACY_LANG_KEY);
    return isLanguage(stored) ? stored : null;
  } catch {
    return null;
  }
}

function removeLegacyLanguage(): void {
  try {
    localStorage.removeItem(LEGACY_LANG_KEY);
  } catch {
    /* storage unavailable — legacy key simply stays */
  }
}

export function loadUiPreferences(): UiPreferences {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : {};
    const record: Record<string, unknown> =
      typeof parsed === 'object' && parsed !== null
        ? (parsed as Record<string, unknown>)
        : {};
    const hasOwnLanguage = isLanguage(record.language);
    const legacy = hasOwnLanguage ? null : readLegacyLanguage();
    const merged: UiPreferences = {
      sidebarPinned:
        typeof record.sidebarPinned === 'boolean'
          ? record.sidebarPinned
          : DEFAULTS.sidebarPinned,
      language: hasOwnLanguage
        ? (record.language as UiLanguage)
        : (legacy ?? DEFAULTS.language),
      windowSize: isWindowSize(record.windowSize)
        ? {
            width: Math.round((record.windowSize as WindowSize).width),
            height: Math.round((record.windowSize as WindowSize).height),
          }
        : { ...DEFAULTS.windowSize },
    };
    if (legacy !== null) {
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(merged));
      } catch {
        /* storage unavailable — merged prefs apply for this session only */
      }
      removeLegacyLanguage();
    }
    return merged;
  } catch {
    const legacy = readLegacyLanguage();
    if (legacy !== null) return { ...DEFAULTS, language: legacy };
    return { ...DEFAULTS, windowSize: { ...DEFAULTS.windowSize } };
  }
}

/** The language this PC's user picked, or null if they never picked one. (The default does not count.) */
export function loadLocalLanguage(): UiLanguage | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    if (typeof parsed === 'object' && parsed !== null) {
      const { language } = parsed as Record<string, unknown>;
      if (isLanguage(language)) return language;
    }
  } catch {
    /* storage unavailable or unreadable: no saved choice */
  }
  return readLegacyLanguage();
}

export function saveUiPreferences(prefs: UiPreferences): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    /* storage unavailable — preferences apply for this session only */
  }
}

/** Record the last known viewport size. Ignores invalid values. */
export function updateWindowSize(width: number, height: number): void {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return;
  }
  const current = loadUiPreferences();
  saveUiPreferences({
    ...current,
    windowSize: { width: Math.round(width), height: Math.round(height) },
  });
}
