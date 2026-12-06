import type { PayChoice } from './payInput.ts'

/** The Pay choice made so far. `partMethod` matters only for `part` (Part now, rest later). */
export interface DrawerChoice {
  choice: PayChoice
  partMethod?: 'cash' | 'card'
}

/**
 * Says when the till should warn that no drawer is open. Cash goes into the drawer, so the
 * warning shows before anything is chosen, for cash, and for part-now paid in cash.
 * Card, pay later and part-now by card never touch the drawer.
 */
export function drawerNotice(drawerOpen: boolean, current: DrawerChoice | null): 'open_drawer' | null {
  if (drawerOpen) return null
  if (current === null) return 'open_drawer'
  if (current.choice === 'cash') return 'open_drawer'
  if (current.choice === 'part' && current.partMethod !== 'card') return 'open_drawer'
  return null
}
