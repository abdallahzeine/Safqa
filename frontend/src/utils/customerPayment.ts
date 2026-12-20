import type { CommandInput, DocumentRequest, Id } from '../api/contracts'
import { formatWire } from './money'

export type CustomerPaymentInput = CommandInput<'customer_payment_create'>

/**
 * The one request for a customer's payment, with a new reference. Rust spreads it over their debts and
 * saves every part of it, or none: never one request per debt.
 */
export function customerPaymentInput(
  customer: Id,
  cents: number,
  method: CustomerPaymentInput['method'],
): CustomerPaymentInput {
  return { client_reference: crypto.randomUUID(), customer_id: customer, amount: formatWire(cents), method }
}

/**
 * The receipt of one payment in a customer's ledger, found by that payment's own id. A payment made
 * over several debts prints the receipt it was made with, whichever of its rows is pressed.
 */
export function paymentReceiptRequest(payment: Id): DocumentRequest {
  return { kind: 'payment_receipt', id: payment }
}
