import { useEffect } from 'react'
import { api } from '../api/client'
import { createIdleTracker } from '../utils/idleLock'

const ACTIVITY_EVENTS = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchstart'] as const

/**
 * While `active`, a key, click or touch at the till keeps it open; the shop's idle time with
 * none of them calls `lock`. Rust is told about the activity, because it locks on its own too.
 * With an idle time of 0 the automatic lock is off.
 */
export function useIdleLock(idleMinutes: number, active: boolean, lock: () => void): void {
  useEffect(() => {
    if (!active) return
    const tracker = createIdleTracker({
      idleMinutes,
      // A locked reply reaches the lock listeners through the client, so nothing more to do here.
      sendActivity: () => void api.activity().catch(() => {}),
      onIdle: lock,
    })
    const onActivity = () => tracker.activity()
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, onActivity, { capture: true, passive: true })
    return () => {
      tracker.stop()
      for (const name of ACTIVITY_EVENTS) window.removeEventListener(name, onActivity, { capture: true })
    }
  }, [idleMinutes, active, lock])
}
