// Fake for Tauri's `invoke`. In a test file, put these two lines at the top (vi.mock is hoisted by Vitest):
//   vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
//   import { fake } from '../test/fakeInvoke'      // then call fake.reset() in beforeEach
// Adjust the '../test/' part to the test file's own folder.

type Behaviour =
  | { kind: 'reply'; valueOrFn: unknown }
  | { kind: 'fail'; error: unknown }

const behaviours = new Map<string, Behaviour>()
const sent = new Map<string, unknown[]>()

// The replacement for `invoke` from '@tauri-apps/api/core'.
export async function invoke<T = unknown>(command: string, args?: unknown): Promise<T> {
  sent.set(command, [...(sent.get(command) ?? []), args])

  const behaviour = behaviours.get(command)
  if (behaviour === undefined) {
    throw new Error(
      `fakeInvoke: command "${command}" was not faked. Call fake.reply('${command}', ...) first.`,
    )
  }
  if (behaviour.kind === 'fail') {
    throw behaviour.error
  }
  const { valueOrFn } = behaviour
  return (typeof valueOrFn === 'function' ? valueOrFn(args) : valueOrFn) as T
}

export const fake = {
  // This call and all later calls to `command` resolve with the value (or with fn(args) when a function is given).
  reply(command: string, valueOrFn: unknown) {
    behaviours.set(command, { kind: 'reply', valueOrFn })
  },

  // Calls reject with `error` exactly as given, e.g. { code: 'price_changed', message: '...', details: {...} }.
  fail(command: string, error: unknown) {
    behaviours.set(command, { kind: 'fail', error })
  },

  // Calls reject with something that is not a backend error, like a lost reply.
  // desktopInvoke reports this as `outcome_unknown`.
  lose(command: string) {
    behaviours.set(command, { kind: 'fail', error: 'connection lost' })
  },

  // The args sent to `command`, in order.
  calls(command: string): unknown[] {
    return [...(sent.get(command) ?? [])]
  },

  // Forget every reply, failure and recorded call.
  reset() {
    behaviours.clear()
    sent.clear()
  },
}
