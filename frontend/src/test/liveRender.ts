import type { ReactNode } from 'react'

// Page tests here run in node: there is no browser and no DOM library. This stands in for React's
// state hooks so a page can be driven through its own handlers: `useState` and `useRef` keep their
// values between renders, and a change draws the page again. Effects do not run.
//
// Only a page's own hooks may go through it. Stub every child component that has state of its own,
// or the order of the hooks changes with the children that show.

export function createLiveHooks() {
  let slots: unknown[] = []
  let cursor = 0
  let draw: (() => void) | null = null

  function slot<T>(initial: () => T): number {
    const index = cursor++
    if (!(index in slots)) slots[index] = initial()
    return index
  }

  return {
    /** Call before each draw: the hooks of one render start again from the first. */
    begin() {
      cursor = 0
    },
    /** What to do when state changes: draw the page again. */
    onChange(callback: () => void) {
      draw = callback
    },
    /** Forget every state, for the next test. */
    reset() {
      slots = []
      cursor = 0
      draw = null
    },
    hooks: {
      useState<T>(initial: T | (() => T)) {
        const index = slot(() => (typeof initial === 'function' ? (initial as () => T)() : initial))
        const set = (next: T | ((value: T) => T)) => {
          const value = typeof next === 'function' ? (next as (value: T) => T)(slots[index] as T) : next
          if (Object.is(value, slots[index])) return
          slots[index] = value
          draw?.()
        }
        return [slots[index] as T, set] as const
      },
      useRef<T>(initial: T) {
        return slots[slot(() => ({ current: initial }))] as { current: T }
      },
      useCallback: <T>(callback: T) => callback,
      useMemo: <T>(compute: () => T) => compute(),
      useEffect: () => {},
    },
  }
}

/** The one set of hooks a test file shares with its `vi.mock('react', …)`. */
export const live = createLiveHooks()

type Element = { type?: unknown; props?: { children?: ReactNode; [prop: string]: unknown } }

/** The first element in a tree of React elements (not yet drawn) that `matches`. */
export function findElement(node: unknown, matches: (element: Element) => boolean): Element | null {
  if (Array.isArray(node)) {
    for (const child of node) {
      const found = findElement(child, matches)
      if (found) return found
    }
    return null
  }
  if (typeof node !== 'object' || node === null) return null
  const element = node as Element
  if (matches(element)) return element
  return findElement(element.props?.children, matches)
}
