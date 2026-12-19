import { api } from '../api/client'
import type { CommandInput, CustomerPaymentCreated, Id } from '../api/contracts'
import type { Recorder } from '../api/recorded'
import { runWithRecovery } from '../api/runWithRecovery'
import { formatWire } from './money'

export type CustomerPaymentInput = CommandInput<'customer_payment_create'>

/** The one request for a customer's payment, with a new reference. Rust spreads it over their debts. */
export function customerPaymentInput(
  customer: Id,
  cents: number,
  method: CustomerPaymentInput['method'],
): CustomerPaymentInput {
  return { client_reference: crypto.randomUUID(), customer_id: customer, amount: formatWire(cents), method }
}

export type CustomerPaymentOutcome =
  /** Rust saved it and answered. */
  | { state: 'saved'; result: CustomerPaymentCreated }
  /** The answer was lost, but Rust says it was saved. `result` is what it saved, when that could be read. */
  | { state: 'recovered'; result: CustomerPaymentCreated | null }
  /** The answer was lost and the payment is not confirmed as saved. The request stays stored for the banner. */
  | { state: 'unconfirmed' }

/**
 * Sends the payment as ONE request: Rust saves every part of it, or none. Never one request per debt.
 * A known refusal (overpayment, drawer closed, ...) is thrown as is.
 */
export async function takeCustomerPayment(
  recorder: Recorder,
  input: CustomerPaymentInput,
  onChecking?: () => void,
): Promise<CustomerPaymentOutcome> {
  const outcome = await runWithRecovery(recorder, 'customer_payment_create', input, onChecking)
  if (outcome.state === 'pending' || outcome.state === 'conflict') return { state: 'unconfirmed' }
  if (outcome.state === 'saved') return outcome
  const reply = await api.operationLookup('customer_payment_create', input).catch(() => null)
  const found = reply?.state === 'committed' && reply.command === 'customer_payment_create' ? reply.result : null
  return { state: 'recovered', result: found }
}
