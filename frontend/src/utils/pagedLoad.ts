import type { Page } from '../api/contracts';

/**
 * What a list read page by page looks like at one moment. `first` is the reply to the first page
 * (a command may add figures to it, such as the sales summary) and stays while later pages load.
 * `loading` means a first page is being fetched and `loadingMore` that a later one is.
 */
export interface PagedState<Row, Reply> {
  rows: Row[];
  nextOffset: number | null;
  first: Reply | null;
  loading: boolean;
  loadingMore: boolean;
  error: string | null;
}

export function startingPagedState<Row, Reply>(): PagedState<Row, Reply> {
  return { rows: [], nextOffset: null, first: null, loading: true, loadingMore: false, error: null };
}

/**
 * Reads a list one page at a time and reports each new state to `publish`.
 * - `reload` fetches offset 0 and replaces the rows.
 * - `loadMore` fetches the page after the last one and adds its rows, skipping any row already
 *   shown (a sale made while the list was open moves the later pages by one). It does nothing
 *   on the last page or while another fetch is running.
 * - Only the newest fetch counts. A reply for an older one, or any reply after `stop`, is dropped.
 * It is plain code with no React in it, so it can be tested without a screen. `usePagedLoad` wraps it.
 */
export function createPagedLoader<Row extends { id: number }, Reply extends Page<Row>>(
  fetchPage: (offset: number) => Promise<Reply>,
  describe: (error: unknown) => string,
  publish: (state: PagedState<Row, Reply>) => void,
) {
  let state = startingPagedState<Row, Reply>();
  let newest = 0;
  let running = true;

  function change(next: Partial<PagedState<Row, Reply>>) {
    state = { ...state, ...next };
    publish(state);
  }

  async function fetchInto(offset: number): Promise<void> {
    const mine = ++newest;
    change(offset === 0 ? { loading: true, loadingMore: false, error: null } : { loadingMore: true, error: null });
    try {
      const reply = await fetchPage(offset);
      if (mine !== newest || !running) return;
      if (offset === 0) {
        change({ rows: reply.rows, nextOffset: reply.next_offset, first: reply, loading: false });
        return;
      }
      const shown = new Set(state.rows.map((row) => row.id));
      const added = reply.rows.filter((row) => !shown.has(row.id));
      change({ rows: [...state.rows, ...added], nextOffset: reply.next_offset, loadingMore: false });
    } catch (error) {
      if (mine !== newest || !running) return;
      change({ error: describe(error), loading: false, loadingMore: false });
    }
  }

  return {
    reload: () => fetchInto(0),
    loadMore: () =>
      state.nextOffset === null || state.loading || state.loadingMore
        ? Promise.resolve()
        : fetchInto(state.nextOffset),
    /** The screen is gone or the question changed: nothing still on its way may change the state. */
    stop() {
      running = false;
      newest++;
    },
  };
}
