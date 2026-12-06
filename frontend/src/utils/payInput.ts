import type { CommandInput } from '../api/contracts.ts'
import { formatWire, parseMoney } from './money.ts'

export type PayChoice = 'cash' | 'card' | 'later' | 'part'

export interface PayForm {
  received: string
  amount: string
  customerId?: number
  partMethod: 'cash' | 'card'
}

type SaleCreate = CommandInput<'sale_create'>
export type SalePayment = Pick<SaleCreate, 'amount_paid' | 'customer_id'> & (
  | { method: 'cash'; cash_received?: SaleCreate['cash_received'] }
  | { method: 'card'; cash_received?: never }
)

type PayResult =
  | { ok: SalePayment }
  | { error: 'cash_short'; shortCents: number }
  | { error: 'need_amount' | 'need_customer' | 'part_not_less' | 'bad_amount' }

export function changeOrShort(totalCents: number, receivedText: string): { changeCents: number } | { shortCents: number } | null {
  const receivedCents = parseMoney(receivedText)
  if (receivedCents === null) return null
  if (receivedCents < totalCents) return { shortCents: totalCents - receivedCents }
  return { changeCents: receivedCents - totalCents }
}

export function payInput(choice: PayChoice, totalCents: number, form: PayForm): PayResult {
  switch (choice) {
    case 'cash': {
      const tender = changeOrShort(totalCents, form.received)
      if (tender === null) return { error: form.received.trim() === '' ? 'need_amount' : 'bad_amount' }
      if ('shortCents' in tender) return { error: 'cash_short', shortCents: tender.shortCents }
      return { ok: { method: 'cash', amount_paid: formatWire(totalCents), cash_received: formatWire(totalCents + tender.changeCents) } }
    }
    case 'card':
      return { ok: { method: 'card', amount_paid: formatWire(totalCents) } }
    case 'later': {
      if (form.customerId === undefined) return { error: 'need_customer' }
      return { ok: { method: 'cash', amount_paid: '0.00', customer_id: form.customerId } }
    }
    case 'part': {
      if (form.amount.trim() === '') return { error: 'need_amount' }
      const amountCents = parseMoney(form.amount)
      if (amountCents === null || amountCents === 0) return { error: 'bad_amount' }
      if (amountCents >= totalCents) return { error: 'part_not_less' }
      if (form.customerId === undefined) return { error: 'need_customer' }
      const amount = formatWire(amountCents)
      return form.partMethod === 'cash'
        ? { ok: { method: 'cash', amount_paid: amount, cash_received: amount, customer_id: form.customerId } }
        : { ok: { method: 'card', amount_paid: amount, customer_id: form.customerId } }
    }
  }
}
