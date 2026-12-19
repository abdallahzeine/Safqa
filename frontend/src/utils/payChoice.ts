import type { CheckoutDraft } from './checkout.ts'
import { drawerNotice } from './drawerNotice.ts'
import { payInput, type PayChoice, type PayForm, type SalePayment } from './payInput.ts'

/** Keys 1–4 pick these choices in the Pay panel, in the order the buttons show them. */
export const CHOICE_KEYS: readonly PayChoice[] = ['cash', 'card', 'later', 'part']

export type PayChoiceAction =
  | { type: 'select'; choice: PayChoice }
  | { type: 'confirm' }

export interface PayChoiceContext {
  totalCents: number
  form: PayForm
  canSubmit: boolean
  hasUnavailable: boolean
  drawerKnownOpen: boolean
}

export interface PayChoiceTransition {
  payChoice: PayChoice | null
  draftPatch: Partial<Pick<CheckoutDraft, 'checkoutStatus' | 'method'>> | null
  paymentToSave: SalePayment | null
}

/**
 * The choice the saved draft was left on. Card is paid + card; Pay later is a debt; Part now is
 * partial. Paid + cash with nothing typed is the same as no choice yet, so it gives `null`.
 */
export function choiceFromDraft(
  draft: Pick<CheckoutDraft, 'checkoutStatus' | 'method' | 'received'>,
): PayChoice | null {
  if (draft.checkoutStatus === 'debt') return 'later'
  if (draft.checkoutStatus === 'partial') return 'part'
  if (draft.method === 'card') return 'card'
  return draft.received !== '' ? 'cash' : null
}

/** Which of 1–4 this key press is (by key position, so an Arabic keyboard works too), or `null`. */
export function choiceKeyIndex(e: Pick<KeyboardEvent, 'code' | 'key'>): number | null {
  const byPosition = /^(?:Digit|Numpad)([1-4])$/.exec(e.code)
  if (byPosition) return Number(byPosition[1]) - 1
  return /^[1-4]$/.test(e.key) ? Number(e.key) - 1 : null
}

/** The Pay choice bound to a keyboard shortcut event, or `null`. */
export function choiceForKey(e: Pick<KeyboardEvent, 'code' | 'key'>): PayChoice | null {
  const index = choiceKeyIndex(e)
  return index === null ? null : CHOICE_KEYS[index]
}

/**
 * Handles selecting a payment mode or confirming Save/Enter in the Pay modal.
 * Selecting any mode — including card — only updates the selection and never saves.
 */
export function stepPayChoice(
  payChoice: PayChoice | null,
  action: PayChoiceAction,
  ctx: PayChoiceContext,
): PayChoiceTransition {
  if (action.type === 'select') {
    const { choice } = action
    return {
      payChoice: choice,
      draftPatch: {
        checkoutStatus: choice === 'later' ? 'debt' : choice === 'part' ? 'partial' : 'paid',
        method: choice === 'part' ? ctx.form.partMethod : choice === 'card' ? 'card' : 'cash',
      },
      paymentToSave: null,
    }
  }

  if (payChoice === null || !ctx.canSubmit || ctx.hasUnavailable) {
    return { payChoice, draftPatch: null, paymentToSave: null }
  }
  if (drawerNotice(ctx.drawerKnownOpen, { choice: payChoice, partMethod: ctx.form.partMethod }) === 'open_drawer') {
    return { payChoice, draftPatch: null, paymentToSave: null }
  }
  const result = payInput(payChoice, ctx.totalCents, ctx.form)
  return {
    payChoice,
    draftPatch: null,
    paymentToSave: 'ok' in result ? result.ok : null,
  }
}
