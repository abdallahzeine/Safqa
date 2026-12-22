/** How often, at most, the screen tells Rust that someone is using the till. */
export const ACTIVITY_REPORT_MS = 15_000
const DEFAULT_IDLE_MINUTES = 10

export interface IdleTrackerOptions {
  /** The shop's idle time. 0 turns the lock off; otherwise outside 1 to 60 minutes means 10. */
  idleMinutes: number
  /** Tell Rust the person is still there (`auth_activity`). */
  sendActivity: () => void
  /** Nothing happened for the idle time. Called once; the tracker then stops. */
  onIdle: () => void
}

export interface IdleTracker {
  /** A key, click or touch at the till. */
  activity: () => void
  stop: () => void
}

/**
 * Locks the screen after the idle time with no activity, and keeps Rust's idle clock in step.
 * Reports go out at most every 15 seconds; a report held back is sent when the 15 seconds end,
 * so Rust never counts less activity than the screen does.
 */
export function createIdleTracker({ idleMinutes, sendActivity, onIdle }: IdleTrackerOptions): IdleTracker {
  if (idleMinutes === 0) return { activity: () => {}, stop: () => {} }
  const minutes = Number.isInteger(idleMinutes) && idleMinutes >= 1 && idleMinutes <= 60 ? idleMinutes : DEFAULT_IDLE_MINUTES
  const idleMs = minutes * 60_000
  // Signing in or unlocking just told Rust, so the first report waits its turn.
  let lastReport = Date.now()
  let stopped = false
  let idleTimer: ReturnType<typeof setTimeout> | undefined
  let reportTimer: ReturnType<typeof setTimeout> | undefined

  const report = () => {
    reportTimer = undefined
    lastReport = Date.now()
    sendActivity()
  }
  const armIdle = () => {
    clearTimeout(idleTimer)
    idleTimer = setTimeout(() => {
      stop()
      onIdle()
    }, idleMs)
  }
  const stop = () => {
    stopped = true
    clearTimeout(idleTimer)
    clearTimeout(reportTimer)
    reportTimer = undefined
  }

  armIdle()
  return {
    activity() {
      if (stopped) return
      armIdle()
      if (reportTimer !== undefined) return
      const wait = lastReport + ACTIVITY_REPORT_MS - Date.now()
      if (wait <= 0) report()
      else reportTimer = setTimeout(report, wait)
    },
    stop,
  }
}
