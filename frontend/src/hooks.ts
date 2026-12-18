import { useCallback, useEffect, useRef, useState } from 'react';
import { errorMessage } from './api/client';
import type { Page } from './api/contracts';
import { useLanguage } from './i18n/useLanguage';
import { createPagedLoader, startingPagedState, type PagedState } from './utils/pagedLoad';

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

/**
 * A list read one page at a time. `fetchPage(offset)` gets the page that starts at `offset` (wrap it
 * in useCallback with its filters). The first page loads on mount and again whenever `fetchPage`
 * changes, replacing the rows. `reload()` goes back to the first page. `loadMore()` adds the next page
 * below the rows, skipping a row already shown. A late reply for an older question is dropped.
 * `first` is the reply to the first page, for figures a command sends with it (the sales summary):
 * it stays while more pages load. Failures come back in `error` in the user's language.
 */
export function usePagedLoad<Row extends { id: number }, Reply extends Page<Row>>(
  fetchPage: (offset: number) => Promise<Reply>,
) {
  const { t } = useLanguage();
  const [state, setState] = useState<PagedState<Row, Reply>>(startingPagedState);
  const loader = useRef<ReturnType<typeof createPagedLoader<Row, Reply>> | null>(null);

  // A new question starts a new loader; the old one is stopped so its late replies change nothing.
  useEffect(() => {
    const next = createPagedLoader(fetchPage, (err) => errorMessage(err, t), setState);
    loader.current = next;
    void next.reload();
    return () => {
      next.stop();
      loader.current = null;
    };
  }, [fetchPage, t]);

  const loadMore = useCallback(() => loader.current?.loadMore() ?? Promise.resolve(), []);
  const reload = useCallback(() => loader.current?.reload() ?? Promise.resolve(), []);

  return { ...state, loadMore, reload };
}
