import { useCallback, useEffect, useRef, useState } from 'react';
import { api, apiErrorMessage, type SettingsMap } from './api/client';
import { useToast } from './components/Toast';
import { useLanguage } from './i18n/useLanguage';

/** Value that settles `ms` after the last change (search boxes). */
export function useDebounced<T>(value: T, ms = 300): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

/**
 * Fetch `fn` on mount and whenever `fn` changes (wrap it in useCallback with its params).
 * Stale responses are dropped; failures toast with a retry.
 */
export function useLoad<T>(fn: () => Promise<T>, initial: T) {
  const { t } = useLanguage();
  const { pushError } = useToast();
  const [data, setData] = useState<T>(initial);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(0);
  const [retryTick, setRetryTick] = useState(0);
  const fallback = t.common.noResults;

  const reload = useCallback(async () => {
    const req = ++latest.current;
    setLoading(true);
    setError(null);
    try {
      const result = await fn();
      if (req === latest.current) setData(result);
    } catch (err) {
      if (req !== latest.current) return;
      const message = apiErrorMessage(err, fallback);
      setError(message);
      pushError(message, { onRetry: () => setRetryTick((n) => n + 1) });
    } finally {
      if (req === latest.current) setLoading(false);
    }
  }, [fn, fallback, pushError]);

  // Data fetch on mount / param change / toast retry — intentional effect.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void reload();
  }, [reload, retryTick]);

  return { data, loading, error, reload };
}

/** Shop settings map (shop name, receipt header/footer, auto print). Empty until loaded. */
export function useShopSettings(): SettingsMap {
  const [map, setMap] = useState<SettingsMap>({});
  useEffect(() => {
    let live = true;
    void api.settingsMap().then((next) => {
      if (live) setMap(next);
    });
    return () => {
      live = false;
    };
  }, []);
  return map;
}
