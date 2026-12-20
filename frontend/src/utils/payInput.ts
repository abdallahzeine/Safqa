import type { CommandInput } from '../api/contracts.ts'
import { formatWire, parseMoney } from './money.ts'

export type PayChoice = 'cash' | 'card' | 'later' | 'part'

export interface PayForm {
  /** The cash handed over for the full-cash choice. */
  received: string
  /** The cash handed over for Part now + Cash. Optional: blank means exact money, nothing recorded. */
  partReceived: string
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

/**
 * The change or the shortfall to show while the cashier types the cash handed over. Full cash counts
 * against the total, Part now + Cash against the part amount. `null` when there is nothing to show:
 * nothing typed, an unreadable amount, a part amount that is not valid yet, or no cash in this choice.
 */
export function tenderPreview(choice: PayChoice, totalCents: number, form: PayForm): ReturnType<typeof changeOrShort> {
  if (choice === 'cash') return changeOrShort(totalCents, form.received)
  if (choice !== 'part' || form.partMethod !== 'cash' || form.partReceived.trim() === '') return null
  const amountCents = parseMoney(form.amount)
  if (amountCents === null || amountCents === 0 || amountCents >= totalCents) return null
  return changeOrShort(amountCents, form.partReceived)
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
      // The cash handed over is optional. Blank sends none, so the receipt prints no cash or change
      // lines rather than an invented "received = paid, change 0". Card never reads the box.
      let handedOver: { cash_received: string } | null = null
      if (form.partMethod === 'cash' && form.partReceived.trim() !== '') {
        const tender = changeOrShort(amountCents, form.partReceived)
        if (tender === null) return { error: 'bad_amount' }
        if ('shortCents' in tender) return { error: 'cash_short', shortCents: tender.shortCents }
        handedOver = { cash_received: formatWire(amountCents + tender.changeCents) }
      }
      if (form.customerId === undefined) return { error: 'need_customer' }
      const amount = formatWire(amountCents)
      return form.partMethod === 'cash'
        ? { ok: { method: 'cash', amount_paid: amount, ...handedOver, customer_id: form.customerId } }
        : { ok: { method: 'card', amount_paid: amount, customer_id: form.customerId } }
    }
  }
}
