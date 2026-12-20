import { expect, test } from 'vitest'
import { customerPaymentInput } from './customerPayment'

const customer = customerPaymentInput(7 as never, 8000, 'cash')

test('a payment is one request with the customer, the whole amount and its own reference', () => {
  expect(customer).toMatchObject({ customer_id: 7, amount: '80.00', method: 'cash' })
  expect(customer.client_reference).toMatch(/^[0-9a-f-]{36}$/)
  expect(customerPaymentInput(7 as never, 8000, 'cash').client_reference).not.toBe(customer.client_reference)
})
