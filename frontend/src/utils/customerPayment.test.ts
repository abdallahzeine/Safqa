import { beforeEach, expect, test, vi } from 'vitest'
import { api } from '../api/client'
import { DesktopInvokeError } from '../api/desktopInvoke'
import type { Recorder } from '../api/recorded'
import { savedPayment } from '../test/customerPayments'
import { customerPaymentInput, takeCustomerPayment } from './customerPayment'

vi.mock('../api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../api/client')>()
  return { ...actual, api: { ...actual.api, operationLookup: vi.fn() } }
})

const lookup = vi.mocked(api.operationLookup)

function recorderThat(run: () => Promise<unknown>, found?: unknown) {
  const recorder = { run: vi.fn(run), lookup: vi.fn(async () => found) }
  return { recorder, asRecorder: recorder as unknown as Recorder }
}

const customer = customerPaymentInput(7 as never, 8000, 'cash')

beforeEach(() => lookup.mockReset())

test('a payment is one request with the customer, the whole amount and its own reference', () => {
  expect(customer).toMatchObject({ customer_id: 7, amount: '80.00', method: 'cash' })
  expect(customer.client_reference).toMatch(/^[0-9a-f-]{36}$/)
  expect(customerPaymentInput(7 as never, 8000, 'cash').client_reference).not.toBe(customer.client_reference)
})

test('a payment over several debts is sent once, as one command', async () => {
  const { recorder, asRecorder } = recorderThat(async () => savedPayment())
  const outcome = await takeCustomerPayment(asRecorder, customer)
  expect(recorder.run).toHaveBeenCalledTimes(1)
  expect(recorder.run).toHaveBeenCalledWith('customer_payment_create', customer)
  expect(outcome).toMatchObject({ state: 'saved', result: { amount: '80.00' } })
  expect(lookup).not.toHaveBeenCalled()
})

test('a refusal is passed on as it is, and nothing is asked afterwards', async () => {
  const refusal = new DesktopInvokeError({ kind: 'backend', error: { code: 'overpayment', message: 'too much' } })
  const { recorder, asRecorder } = recorderThat(async () => { throw refusal })
  await expect(takeCustomerPayment(asRecorder, customer)).rejects.toBe(refusal)
  expect(recorder.run).toHaveBeenCalledTimes(1)
  expect(lookup).not.toHaveBeenCalled()
})

test('a lost answer for a payment that Rust did save is read back, not paid again', async () => {
  const { recorder, asRecorder } = recorderThat(
    async () => { throw new DesktopInvokeError({ kind: 'outcome_unknown' }) },
    { state: 'committed' },
  )
  lookup.mockResolvedValue({
    state: 'committed',
    command: 'customer_payment_create',
    result: { ...savedPayment({ duplicate: true }), duplicate: true },
  })
  const checking = vi.fn()
  const outcome = await takeCustomerPayment(asRecorder, customer, checking)
  expect(recorder.run).toHaveBeenCalledTimes(1)
  expect(checking).toHaveBeenCalledTimes(1)
  expect(outcome).toMatchObject({ state: 'recovered', result: { amount: '80.00' } })
})

test('a lost answer that cannot be confirmed leaves the payment as not confirmed', async () => {
  const { recorder, asRecorder } = recorderThat(
    async () => { throw new DesktopInvokeError({ kind: 'outcome_unknown' }) },
    { state: 'absent' },
  )
  expect(await takeCustomerPayment(asRecorder, customer)).toEqual({ state: 'unconfirmed' })
  expect(recorder.run).toHaveBeenCalledTimes(1)
})

test('a reference already used for something else is not confirmed either', async () => {
  const { asRecorder } = recorderThat(
    async () => { throw new DesktopInvokeError({ kind: 'invalid_response' }) },
    { state: 'mismatch' },
  )
  expect(await takeCustomerPayment(asRecorder, customer)).toEqual({ state: 'unconfirmed' })
})
