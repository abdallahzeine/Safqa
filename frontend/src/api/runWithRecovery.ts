// What a page does when it sends a recorded command (debt, debt payment, drawer open,
// cash in/out): run it through the recorder, and if the reply was lost, ask Rust
// whether it was saved before telling the user anything.
import { apiErrorCode } from './client'
import type { CommandInput, CommandOutput } from './contracts'
import { referenceConflict, type Recorder, type RecordedCommand } from './recorded'
import type { PendingOperation } from '../utils/pendingOperations'

export type RecordedRun<Command extends RecordedCommand> =
  /** Rust saved it and answered. */
  | { state: 'saved'; result: CommandOutput<Command> }
  /** The answer was lost, but Rust says it was saved. `result` is what its one lookup returned. */
  | { state: 'recovered'; result: CommandOutput<Command> }
  /** The answer was lost and Rust has no record of it: not saved. The request stays stored for the banner. */
  | { state: 'pending'; error: unknown }
  /** The answer was lost and Rust saved something else under this reference: not saved, still stored. */
  | { state: 'conflict'; error: unknown }

/**
 * Sends `input` (which must already hold its `client_reference`). A known rejection
 * (validation, overpayment, ...) is thrown as is, so the page shows `errorMessage(err, t)`.
 * `onChecking` runs when the answer was lost and the lookup starts, so the page can say "checking…".
 */
export async function runWithRecovery<Command extends RecordedCommand>(
  recorder: Recorder,
  command: Command,
  input: CommandInput<Command>,
  onChecking?: () => void,
): Promise<RecordedRun<Command>> {
  try {
    return { state: 'saved', result: await recorder.run(command, input) }
  } catch (err) {
    const code = apiErrorCode(err)
    if (code !== 'outcome_unknown' && code !== 'invalid_response') throw err

    onChecking?.()
    // Ask about this very request, whatever is still stored. Only a positive match means saved.
    const found = await recorder.lookup({ command, input } as PendingOperation).catch(() => null)
    // lookup() has already checked that the saved request is this command.
    if (found?.state === 'committed') return { state: 'recovered', result: found.result as CommandOutput<Command> }
    if (found?.state === 'mismatch') return { state: 'conflict', error: referenceConflict() }
    return { state: 'pending', error: err }
  }
}
