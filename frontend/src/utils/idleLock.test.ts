import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { createIdleTracker } from './idleLock'

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-22T06:00:00Z'))
})
afterEach(() => {
  vi.useRealTimers()
})

function tracker(idleMinutes = 1) {
  const sendActivity = vi.fn()
  const onIdle = vi.fn()
  const idle = createIdleTracker({ idleMinutes, sendActivity, onIdle })
  return { idle, sendActivity, onIdle }
}

test('nothing happening for the idle time locks once', () => {
  const { idle, onIdle, sendActivity } = tracker(1)
  vi.advanceTimersByTime(59_999)
  expect(onIdle).not.toHaveBeenCalled()
  vi.advanceTimersByTime(1)
  expect(onIdle).toHaveBeenCalledTimes(1)
  vi.advanceTimersByTime(600_000)
  idle.activity()
  expect(onIdle).toHaveBeenCalledTimes(1)
  expect(sendActivity).not.toHaveBeenCalled()
})

test('activity pushes the lock back and tells Rust at most every 15 seconds, the last one too', () => {
  const { idle, onIdle, sendActivity } = tracker(1)
  vi.advanceTimersByTime(20_000)
  idle.activity()
  expect(sendActivity).toHaveBeenCalledTimes(1)
  vi.advanceTimersByTime(5_000)
  idle.activity()
  idle.activity()
  expect(sendActivity).toHaveBeenCalledTimes(1)
  // The trailing report comes 15 seconds after the last one, so Rust never sees less activity than the screen.
  vi.advanceTimersByTime(10_000)
  expect(sendActivity).toHaveBeenCalledTimes(2)
  // The last activity was at 25 s: the lock comes at 85 s.
  vi.advanceTimersByTime(49_999)
  expect(onIdle).not.toHaveBeenCalled()
  vi.advanceTimersByTime(1)
  expect(onIdle).toHaveBeenCalledTimes(1)
  expect(sendActivity).toHaveBeenCalledTimes(2)
})

test('stopping clears every timer', () => {
  const { idle, onIdle, sendActivity } = tracker(10)
  vi.advanceTimersByTime(16_000)
  idle.activity()
  idle.activity()
  idle.stop()
  vi.advanceTimersByTime(3_600_000)
  expect(onIdle).not.toHaveBeenCalled()
  expect(sendActivity).toHaveBeenCalledTimes(1)
})

test('with 0 the automatic lock is off: it never locks and reports nothing', () => {
  const { idle, onIdle, sendActivity } = tracker(0)
  vi.advanceTimersByTime(20_000)
  idle.activity()
  vi.advanceTimersByTime(3_600_000)
  idle.activity()
  expect(onIdle).not.toHaveBeenCalled()
  expect(sendActivity).not.toHaveBeenCalled()
  expect(vi.getTimerCount()).toBe(0)
  idle.stop()
})

test('an idle time that is not 0 to 60 minutes uses the default of 10', () => {
  for (const minutes of [-1, 61, 1.5, Number.NaN]) {
    const { onIdle, idle } = tracker(minutes)
    vi.advanceTimersByTime(599_999)
    expect(onIdle).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(onIdle).toHaveBeenCalledTimes(1)
    idle.stop()
  }
})
