import { invoke } from '@tauri-apps/api/core'
import {
  apiErrorSchema,
  commandSchemas,
  parseCommandOutput,
  type ApiError,
  type CommandEnvelope,
  type CommandName,
  type CommandOutput,
} from './contracts'

// A union of pairs keeps the name and envelope correlated when callers narrow a command.
type CommandCall = {
  [Name in CommandName]: [name: Name, envelope: CommandEnvelope<Name>]
}[CommandName]

export type DesktopInvokeFailure =
  | { kind: 'invalid_request' }
  | { kind: 'backend'; error: ApiError }
  | { kind: 'outcome_unknown' }
  | { kind: 'invalid_response' }
  | { kind: 'stale_recorder' }

const failureMessages = {
  invalid_request: 'The desktop request is invalid.',
  backend: 'The desktop command was rejected.',
  outcome_unknown: 'The desktop command outcome is unknown.',
  invalid_response: 'The desktop response is invalid. The command may have completed.',
  stale_recorder: 'Stale recorder. The active session or shop data has changed.',
} satisfies Record<DesktopInvokeFailure['kind'], string>

export class DesktopInvokeError extends Error {
  readonly failure: DesktopInvokeFailure

  constructor(failure: DesktopInvokeFailure) {
    super(failureMessages[failure.kind])
    this.name = 'DesktopInvokeError'
    this.failure = failure
  }
}

export async function desktopInvoke<Call extends CommandCall>(
  ...call: Call
): Promise<CommandOutput<Call[0]>> {
  const name: Call[0] = call[0]
  if (typeof name !== 'string' || !Object.hasOwn(commandSchemas, name)) {
    throw new DesktopInvokeError({ kind: 'invalid_request' })
  }

  let args
  try {
    args = commandSchemas[name].envelope.parse(call[1])
  } catch {
    throw new DesktopInvokeError({ kind: 'invalid_request' })
  }

  let response: unknown
  try {
    response = await invoke<unknown>(name, args)
  } catch (reason) {
    let error: ApiError
    try {
      error = apiErrorSchema.parse(reason)
    } catch {
      throw new DesktopInvokeError({ kind: 'outcome_unknown' })
    }
    throw new DesktopInvokeError({ kind: 'backend', error })
  }

  try {
    return parseCommandOutput(name, response)
  } catch {
    throw new DesktopInvokeError({ kind: 'invalid_response' })
  }
}
