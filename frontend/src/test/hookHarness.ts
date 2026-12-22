// Like liveRender.ts, but effects run and follow their dependencies, for work that only happens in an
// effect (a question asked after sign-in, a timer). In a test file:
//   vi.mock('react', async (original) => ({ ...(await original<object>()), ...(await import('../test/hookHarness')).hooks }))
// Then call a component as a function inside `draw`, and draw again after a reply has arrived.

interface Slot {
  value?: unknown
  deps?: readonly unknown[]
  cleanup?: () => void
  set?: (change: unknown) => void
}

let slots: Slot[] = []
let cursor = 0
let effects: (() => void)[] = []

function next(create: () => Slot): Slot {
  const index = cursor++
  slots[index] ??= create()
  return slots[index]
}

const unchanged = (before: readonly unknown[] | undefined, after: readonly unknown[] | undefined) =>
  before !== undefined && after !== undefined && before.length === after.length
  && before.every((value, index) => Object.is(value, after[index]))

function kept<T>(compute: () => T, deps?: readonly unknown[]): T {
  const slot = next(() => ({}))
  if (!unchanged(slot.deps, deps)) {
    slot.value = compute()
    slot.deps = deps
  }
  return slot.value as T
}

export const hooks = {
  useMemo: kept,
  useCallback: <T>(callback: T, deps?: readonly unknown[]) => kept(() => callback, deps),
  useRef: <T>(initial: T) => next(() => ({ value: { current: initial } })).value as { current: T },
  useState<T>(initial: T | (() => T)) {
    const slot = next(() => ({ value: typeof initial === 'function' ? (initial as () => T)() : initial }))
    // One setter per state, as in React, so it can sit in a dependency list.
    slot.set ??= (change: unknown) => {
      slot.value = typeof change === 'function' ? (change as (before: T) => T)(slot.value as T) : change
    }
    return [slot.value as T, slot.set as (change: T | ((before: T) => T)) => void] as const
  },
  useEffect(run: () => unknown, deps?: readonly unknown[]) {
    const slot = next(() => ({}))
    if (unchanged(slot.deps, deps)) return
    slot.deps = deps
    effects.push(() => {
      slot.cleanup?.()
      const cleanup = run()
      slot.cleanup = typeof cleanup === 'function' ? (cleanup as () => void) : undefined
    })
  },
}

/** One render: the component's hooks start again from the first, then the effects that are due run. */
export function draw<T>(component: () => T): T {
  cursor = 0
  const result = component()
  for (const effect of effects.splice(0)) effect()
  return result
}

/** Runs the cleanups and forgets every state, as leaving the screen does. */
export function unmount(): void {
  for (const slot of slots) slot.cleanup?.()
  slots = []
  cursor = 0
  effects = []
}
