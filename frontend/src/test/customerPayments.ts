import { parseCommandOutput, type CustomerPaymentCreated } from '../api/contracts'

// What Rust answers for a payment of 80.00 that was spread over two debts.
export function savedPayment(fields: Record<string, unknown> = {}): CustomerPaymentCreated {
  return parseCommandOutput('customer_payment_create', {
    customer_id: 7,
    customer_name: 'Ahmad',
    customer_phone: null,
    amount: '80.00',
    method: 'cash',
    balance_before: '100.00',
    balance_after: '20.00',
    occurred_at: '2026-11-24T11:30:00.000000Z',
    recorded_by: 1,
    cash_attached: true,
    payments: [
      { id: 11, debt: 3, sale: null, order_number: null, amount: '40.00', remaining: '0.00' },
      { id: 12, debt: 4, sale: 9, order_number: 5, amount: '40.00', remaining: '20.00' },
    ],
    duplicate: false,
    ...fields,
  })
}
