import { useCallback, useEffect, useRef, useState } from 'react';
import { errorMessage } from './api/client';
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
 * Stale responses are dropped. A failure comes back in `error` (already in the user's language):
 * the screen shows it where the data would be, with a retry that calls `reload`.
 */
export function useLoad<T>(fn: () => Promise<T>, initial: T) {
  const { t } = useLanguage();
  const [data, setData] = useState<T>(initial);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(0);

  const reload = useCallback(async () => {
    const req = ++latest.current;
    setLoading(true);
    setError(null);
    try {
      const result = await fn();
      if (req === latest.current) setData(result);
    } catch (err) {
      if (req !== latest.current) return;
      setError(errorMessage(err, t));
    } finally {
      if (req === latest.current) setLoading(false);
    }
  }, [fn, t]);

  // Data fetch on mount / param change — intentional effect.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void reload();
  }, [reload]);

  return { data, loading, error, reload };
}
