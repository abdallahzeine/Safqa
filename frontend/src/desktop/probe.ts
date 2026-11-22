import type { AppStatus } from '../api/contracts'
import { desktopInvoke } from '../api/desktopInvoke'

export type { AppStatus }

// Development console: (await import('/src/desktop/probe.ts')).probeDesktop()
// No production page imports this module or changes its existing transport.
export async function probeDesktop(): Promise<AppStatus> {
  if (!import.meta.env.DEV) throw new Error('Development probe only')
  return desktopInvoke('app_status', { input: {} })
}
