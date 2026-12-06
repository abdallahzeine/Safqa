/**
 * Whether to read this sign-in's saved list of unconfirmed requests and start its recorder now.
 * A locked till waits: Rust refuses the read until the same person unlocks, and a recorder started
 * without its list would refuse every write for the rest of the sign-in. A lock and unlock keep the
 * recorder already open, so requests it holds are not dropped.
 */
export function shouldOpenRecorder(key: string | null, openedKey: string | null, locked: boolean): key is string {
  return key !== null && key !== openedKey && !locked
}
