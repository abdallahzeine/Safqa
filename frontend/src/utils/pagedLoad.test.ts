import { expect, test } from 'vitest'
import { createPagedLoader, type PagedState } from './pagedLoad'

type Row = { id: number }
type Reply = { rows: Row[]; next_offset: number | null; summary?: string }

const rows = (...ids: number[]): Row[] => ids.map((id) => ({ id }))

// A fetch function whose replies the test settles by hand, one call at a time.
function manualFetch() {
  const calls: { offset: number; resolve: (reply: Reply) => void; reject: (error: unknown) => void }[] = []
  return {
    calls,
    fetchPage: (offset: number) =>
      new Promise<Reply>((resolve, reject) => {
        calls.push({ offset, resolve, reject })
      }),
  }
}

function loaderFor(fetchPage: (offset: number) => Promise<Reply>) {
  const seen: PagedState<Row, Reply>[] = []
  const loader = createPagedLoader<Row, Reply>(fetchPage, (error) => `failed: ${String(error)}`, (state) => seen.push(state))
  return { loader, seen, last: () => seen[seen.length - 1] }
}

// Let a settled promise run its continuation.
const settle = () => new Promise<void>((done) => setTimeout(done, 0))

test('the first fetch asks for offset 0, shows a loading state, then the rows and where the next page starts', async () => {
  const fetching = manualFetch()
  const { loader, seen, last } = loaderFor(fetching.fetchPage)

  const done = loader.reload()
  expect(fetching.calls.map((call) => call.offset)).toEqual([0])
  expect(last()).toMatchObject({ loading: true, loadingMore: false, rows: [], nextOffset: null, error: null })

  fetching.calls[0].resolve({ rows: rows(9, 8), next_offset: 2, summary: 'first' })
  await done

  expect(last()).toMatchObject({ loading: false, rows: rows(9, 8), nextOffset: 2, error: null })
  expect(last().first?.summary).toBe('first')
  expect(seen.length).toBeGreaterThan(1)
})

test('load more asks for the next offset and adds the rows below, skipping any already shown', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(9, 8, 7), next_offset: 3 })
  await first

  const more = loader.loadMore()
  expect(fetching.calls[1].offset).toBe(3)
  expect(last()).toMatchObject({ loading: false, loadingMore: true, rows: rows(9, 8, 7) })
  // A sale was added while the list was open, so one row of the next page was already shown.
  fetching.calls[1].resolve({ rows: rows(7, 6, 5), next_offset: 6 })
  await more

  expect(last()).toMatchObject({ loadingMore: false, rows: rows(9, 8, 7, 6, 5), nextOffset: 6 })
})

test('the last page ends the list and load more then does nothing', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(2), next_offset: 1 })
  await first
  const more = loader.loadMore()
  fetching.calls[1].resolve({ rows: rows(1), next_offset: null })
  await more

  expect(last()).toMatchObject({ rows: rows(2, 1), nextOffset: null })
  await loader.loadMore()
  expect(fetching.calls).toHaveLength(2)
})

test('the first page reply stays while more pages load, so figures taken from it stay put', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(3), next_offset: 1, summary: 'whole period' })
  await first
  const more = loader.loadMore()
  expect(last().first?.summary).toBe('whole period')
  fetching.calls[1].resolve({ rows: rows(2), next_offset: null, summary: 'must not replace it' })
  await more

  expect(last().first?.summary).toBe('whole period')
})

test('load more is ignored while a fetch is already running', async () => {
  const fetching = manualFetch()
  const { loader } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  await loader.loadMore()
  expect(fetching.calls).toHaveLength(1)
  fetching.calls[0].resolve({ rows: rows(3, 2), next_offset: 2 })
  await first

  const more = loader.loadMore()
  await loader.loadMore()
  expect(fetching.calls).toHaveLength(2)
  fetching.calls[1].resolve({ rows: rows(1), next_offset: null })
  await more
})

test('reload goes back to offset 0 and replaces the rows', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(5, 4), next_offset: 2 })
  await first
  const more = loader.loadMore()
  fetching.calls[1].resolve({ rows: rows(3, 2), next_offset: 4 })
  await more
  expect(last().rows).toEqual(rows(5, 4, 3, 2))

  const again = loader.reload()
  expect(fetching.calls[2].offset).toBe(0)
  expect(last()).toMatchObject({ loading: true, loadingMore: false })
  fetching.calls[2].resolve({ rows: rows(6, 5), next_offset: 2, summary: 'fresh' })
  await again

  expect(last()).toMatchObject({ loading: false, rows: rows(6, 5), nextOffset: 2 })
  expect(last().first?.summary).toBe('fresh')
})

test('a late reply for an older reload is dropped', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const old = loader.reload()
  const current = loader.reload()

  fetching.calls[1].resolve({ rows: rows(2), next_offset: null })
  await current
  fetching.calls[0].resolve({ rows: rows(1), next_offset: 1 })
  await old
  await settle()

  expect(last()).toMatchObject({ loading: false, rows: rows(2), nextOffset: null })
})

test('a late load more reply is dropped once the list was reloaded', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(9, 8), next_offset: 2 })
  await first
  const more = loader.loadMore()
  const again = loader.reload()

  fetching.calls[2].resolve({ rows: rows(10, 9), next_offset: 2 })
  await again
  fetching.calls[1].resolve({ rows: rows(7, 6), next_offset: 4 })
  await more
  await settle()

  expect(last()).toMatchObject({ rows: rows(10, 9), nextOffset: 2, loadingMore: false })
})

test('a failed first page shows the error and a reload clears it', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].reject('storage down')
  await first
  expect(last()).toMatchObject({ loading: false, error: 'failed: storage down', rows: [] })

  const again = loader.reload()
  expect(last()).toMatchObject({ loading: true, error: null })
  fetching.calls[1].resolve({ rows: rows(1), next_offset: null })
  await again
  expect(last()).toMatchObject({ loading: false, error: null, rows: rows(1) })
})

test('a failed load more keeps the rows already shown', async () => {
  const fetching = manualFetch()
  const { loader, last } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  fetching.calls[0].resolve({ rows: rows(3, 2), next_offset: 2 })
  await first
  const more = loader.loadMore()
  fetching.calls[1].reject('storage down')
  await more

  expect(last()).toMatchObject({ loadingMore: false, error: 'failed: storage down', rows: rows(3, 2), nextOffset: 2 })
})

test('once stopped, a reply changes nothing', async () => {
  const fetching = manualFetch()
  const { loader, seen } = loaderFor(fetching.fetchPage)
  const first = loader.reload()
  const shown = seen.length
  loader.stop()
  fetching.calls[0].resolve({ rows: rows(1), next_offset: null })
  await first

  expect(seen).toHaveLength(shown)
})
