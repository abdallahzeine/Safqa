import { backendError } from '../api/client.ts'
import type { CommandInput, SaleCreated, Variant } from '../api/contracts.ts'
import type { ShopSettings } from '../settings/shopSettings.ts'
import type { CartDraftInput } from './cartPersistence.ts'
import { formatWire, lineTotal, parseMoney, sumCents, wireToCents } from './money.ts'

/**
 * One line of the cart, as saved by `createCartPersistence`. `unavailable` is
 * set by a `price_changed` or `not_sellable` refusal for a size the shop cannot sell.
 */
export type CartLine = CartDraftInput['lines'][number] & { unavailable?: boolean }

/**
 * What the cashier has typed in the checkout dialog. `received` is the cash for the full-cash choice and
 * `partReceived` the cash for Part now + Cash; each is '' when nothing is typed, and neither fills the other.
 */
export type CheckoutDraft = CartDraftInput['checkout'] & { received: string; partReceived: string }

export type SaleInput = CommandInput<'sale_create'>

export type CheckoutStatus = 'paid' | 'partial' | 'debt' | 'overpaid'

export interface CheckoutResult {
  sale: SaleCreated['sale']
  shouldPrint: boolean
  note: 'outside_shift' | null
}

export type PayChoice = 'cash' | 'card' | 'later' | 'part'

type PartMethod = 'cash' | 'card'

interface PayForm {
  /** The cash handed over for the full-cash choice. */
  received: string
  /** The cash handed over for Part now + Cash. Optional: blank means exact money, nothing recorded. */
  partReceived: string
  amount: string
  customerId?: number
  partMethod: PartMethod
}

type SaleCreate = CommandInput<'sale_create'>
type SalePayment = Pick<SaleCreate, 'amount_paid' | 'customer_id'> & (
  | { method: 'cash'; cash_received?: SaleCreate['cash_received'] }
  | { method: 'card'; cash_received?: never }
)

type PayResult =
  | { ok: SalePayment }
  | { error: 'cash_short'; shortCents: number }
  | { error: 'need_amount' | 'need_customer' | 'part_not_less' | 'bad_amount' }

type Tender = { changeCents: number } | { shortCents: number }

/** Everything the checkout rules read. The screen owns these values and hands them over as they are. */
export interface CheckoutInput {
  lines: readonly CartLine[]
  draft: CheckoutDraft
  /** The choice picked in the Pay panel, `null` before one is. */
  choice: PayChoice | null
  /** What Rust last said about the drawer: `null` until it has answered, and then no notice shows. */
  drawerOpen: boolean | null
  /** Settings are loaded and no sale is being saved, checked or waiting. */
  idle: boolean
  /** What Rust refused on the last try, until the cashier changes something. */
  refusal: { shortCents: number | null; error: string | null }
}

/** The one line under the Pay panel's form, in the order it takes precedence. */
export type CheckoutMessage =
  | { kind: 'server_error'; text: string }
  | { kind: 'short'; cents: number }
  | { kind: 'change'; cents: number }
  | { kind: 'pick_customer' }
  | { kind: 'part_not_less' }
  | { kind: 'bad_amount'; part: boolean }
  | { kind: 'card_hint' }

export interface CheckoutView {
  totalCents: number
  /** The Pay button works: the till is idle and the cart has something in it. */
  canOpen: boolean
  /** The Save button works, and `saleInput` gives a sale. */
  canConfirm: boolean
  /** The method Part now takes its payment with. */
  partMethod: PartMethod
  /** What this payment puts on the customer's account, or `null` while it puts nothing there. */
  debtCents: number | null
  message: CheckoutMessage | null
  /** The message line is drawn as an error: Rust refused, or what was typed cannot be saved. Nothing typed yet is not one. */
  isError: boolean
  /** The till warns that no drawer is open, before anything is chosen. */
  pageDrawerNotice: 'open_drawer' | null
  /** The Pay panel warns that the choice made so far would put cash in a drawer that is not open. */
  payDrawerNotice: 'open_drawer' | null
}

/** What Rust's refusal of a sale does on the screen. `update` is the new cart for a refusal that changes it. */
export type RefusalEffect =
  | { kind: 'price_changed' | 'not_sellable'; update: (lines: readonly CartLine[]) => CartLine[] }
  | { kind: 'cash_short'; shortCents: number }

/** Compares what is paid with the total. A zero total with nothing paid counts as paid. */
export function checkoutStatus(totalCents: number, paidCents: number): CheckoutStatus {
  if (paidCents > totalCents) return 'overpaid'
  if (paidCents === totalCents) return 'paid'
  if (paidCents === 0) return 'debt'
  return 'partial'
}

/** What the screen shows and does after a sale is saved or recovered by lookup. */
export function checkoutResult(
  reply: SaleCreated,
  settings: Pick<ShopSettings, 'autoPrint'>,
  fromLookup: boolean,
): CheckoutResult {
  return {
    sale: reply.sale,
    shouldPrint: settings.autoPrint && !reply.duplicate && !fromLookup,
    note: reply.cash_attached === false ? 'outside_shift' : null,
  }
}

/**
 * What the Pay button, the Pay panel and its Save button show and allow. `canConfirm` is the one
 * answer to "can this be saved now": the Save button reads it and `saleInput` agrees with it.
 */
export function checkoutView(input: CheckoutInput): CheckoutView {
  return evaluate(input).view
}

/**
 * The exact `sale_create` input, or `null` while `checkoutView(input).canConfirm` is false. The lines
 * keep the cart's order, the order the cashier rang them up: Rust saves, shows and prints them in it.
 */
export function saleInput(input: CheckoutInput, reference: string): SaleInput | null {
  const { payment } = evaluate(input)
  if (payment === null) return null
  return {
    client_reference: reference,
    lines: input.lines.map(line => ({
      variant: line.variant,
      quantity: line.quantity,
      expected_unit_price: line.expected_unit_price,
    })),
    ...payment,
  }
}

/** The draft fields that go with picking `choice`. Part now keeps the method its payment already had. */
export function choiceDraftPatch(
  choice: PayChoice,
  draft: Pick<CheckoutDraft, 'method'>,
): Pick<CheckoutDraft, 'checkoutStatus' | 'method'> {
  return {
    checkoutStatus: choice === 'later' ? 'debt' : choice === 'part' ? 'partial' : 'paid',
    method: choice === 'part' ? partMethodOf(draft) : choice === 'card' ? 'card' : 'cash',
  }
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

/** Keys 1–4 pick these choices in the Pay panel, in the order the buttons show them. */
const CHOICE_KEYS: readonly PayChoice[] = ['cash', 'card', 'later', 'part']

/** The Pay choice bound to a keyboard shortcut event, or `null`. Keys count by position, so an Arabic keyboard works too. */
export function choiceForKey(e: Pick<KeyboardEvent, 'code' | 'key'>): PayChoice | null {
  const byPosition = /^(?:Digit|Numpad)([1-4])$/.exec(e.code)
  if (byPosition) return CHOICE_KEYS[Number(byPosition[1]) - 1]
  return /^[1-4]$/.test(e.key) ? CHOICE_KEYS[Number(e.key) - 1] : null
}

/** The change to hand back for a saved sale, in cents, or `null` when there is none. */
export function changeDue(change: string | null | undefined): number | null {
  if (change == null) return null
  const cents = wireToCents(change)
  return cents > 0 ? cents : null
}

type PayKey = Pick<KeyboardEvent, 'key' | 'code' | 'repeat' | 'defaultPrevented' | 'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey'>

/**
 * What a key does on the sales screen: F2 opens the closed Pay panel, 1–4 pick a choice in the open one.
 * `ignore` is a key the screen takes and does nothing with; `null` is not the screen's key.
 */
export function payKeyAction(
  e: PayKey,
  state: { blocked: boolean; payOpen: boolean; inTextField: boolean },
): 'open_pay' | 'ignore' | PayChoice | null {
  if (state.blocked || e.defaultPrevented || e.repeat || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return null
  if (e.key === 'F2') return state.payOpen ? 'ignore' : 'open_pay'
  return state.payOpen && !state.inTextField ? choiceForKey(e) : null
}

/**
 * What a refused `sale_create` does on the screen, or `null` for any other failure. A changed price
 * gives the size its new price and marks a switched-off size unavailable; a `not_sellable` reply with
 * sizes marks them; a short cash payment gives the shortfall.
 */
export function refusalEffect(err: unknown): RefusalEffect | null {
  const error = backendError(err)
  if (error === null) return null
  switch (error.code) {
    case 'price_changed': {
      const { variants } = error.details
      return { kind: 'price_changed', update: lines => applyPriceChanges(lines, variants) }
    }
    case 'not_sellable': {
      const ids = error.details?.variants
      return ids === undefined ? null : { kind: 'not_sellable', update: lines => markUnavailable(lines, ids) }
    }
    case 'cash_short':
      return { kind: 'cash_short', shortCents: wireToCents(error.details.short_by) }
    default:
      return null
  }
}

function evaluate(input: CheckoutInput): { view: CheckoutView; payment: SalePayment | null } {
  const { lines, draft, choice, refusal } = input
  const totalCents = cartTotal(lines)
  const form: PayForm = {
    received: draft.received,
    partReceived: draft.partReceived,
    amount: draft.payAmount,
    customerId: draft.customerId,
    partMethod: partMethodOf(draft),
  }
  const hasUnavailable = lines.some(line => line.unavailable === true)
  const canOpen = input.idle && lines.length > 0
  // An unknown drawer (not read yet) counts as open, so nothing false is shown.
  const drawerKnownOpen = input.drawerOpen !== false

  const result = choice === null ? null : payInput(choice, totalCents, form)
  const problem = result && 'error' in result ? result.error : null
  const tender = choice === null ? null : tenderPreview(choice, totalCents, form)
  const payDrawerNotice = choice === null ? null : drawerNotice(drawerKnownOpen, choice, form.partMethod)
  const shortCents = refusal.shortCents ?? (tender && 'shortCents' in tender ? tender.shortCents : null)

  let message: CheckoutMessage | null = null
  if (refusal.error !== null) {
    message = { kind: 'server_error', text: refusal.error }
  } else if (shortCents !== null) {
    message = { kind: 'short', cents: shortCents }
  } else if (tender && 'changeCents' in tender) {
    message = { kind: 'change', cents: tender.changeCents }
  } else if ((choice === 'later' || choice === 'part') && draft.customerId === undefined) {
    message = { kind: 'pick_customer' }
  } else if (problem === 'part_not_less') {
    message = { kind: 'part_not_less' }
  } else if (problem === 'bad_amount') {
    message = { kind: 'bad_amount', part: choice === 'part' }
  } else if (choice === 'card' && !hasUnavailable) {
    message = { kind: 'card_hint' }
  }

  const payment =
    result && 'ok' in result && canOpen && refusal.shortCents === null && !hasUnavailable && payDrawerNotice === null
      ? result.ok
      : null

  return {
    payment,
    view: {
      totalCents,
      canOpen,
      canConfirm: payment !== null,
      partMethod: form.partMethod,
      debtCents: debtOnAccount(choice, totalCents, form.amount),
      message,
      isError: refusal.error !== null || shortCents !== null
        || (problem !== null && problem !== 'need_amount' && problem !== 'need_customer'),
      pageDrawerNotice: drawerNotice(drawerKnownOpen, null, form.partMethod),
      payDrawerNotice,
    },
  }
}

function debtOnAccount(choice: PayChoice | null, totalCents: number, amountText: string): number | null {
  if (choice === 'later') return totalCents > 0 ? totalCents : null
  if (choice !== 'part') return null
  const amountCents = parseMoney(amountText)
  return amountCents === null || amountCents === 0 || amountCents >= totalCents ? null : totalCents - amountCents
}

function partMethodOf(draft: Pick<CheckoutDraft, 'method'>): PartMethod {
  return draft.method === 'card' ? 'card' : 'cash'
}

/** The cart total in cents. */
function cartTotal(lines: readonly CartLine[]): number {
  return sumCents(lines.map(line => lineTotal(line.expected_unit_price, line.quantity)))
}

/**
 * Says when the till should warn that no drawer is open. Cash goes into the drawer, so the
 * warning shows before anything is chosen, for cash, and for part-now paid in cash.
 * Card, pay later and part-now by card never touch the drawer.
 */
function drawerNotice(drawerOpen: boolean, choice: PayChoice | null, partMethod: PartMethod): 'open_drawer' | null {
  if (drawerOpen) return null
  if (choice === null || choice === 'cash') return 'open_drawer'
  return choice === 'part' && partMethod !== 'card' ? 'open_drawer' : null
}

function changeOrShort(totalCents: number, receivedText: string): Tender | null {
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
function tenderPreview(choice: PayChoice, totalCents: number, form: PayForm): Tender | null {
  if (choice === 'cash') return changeOrShort(totalCents, form.received)
  if (choice !== 'part' || form.partMethod !== 'cash' || form.partReceived.trim() === '') return null
  const amountCents = parseMoney(form.amount)
  if (amountCents === null || amountCents === 0 || amountCents >= totalCents) return null
  return changeOrShort(amountCents, form.partReceived)
}

function payInput(choice: PayChoice, totalCents: number, form: PayForm): PayResult {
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

/**
 * After a `price_changed` error: every line whose variant is in the error's
 * list gets the new price. A variant that is switched off marks its line unavailable.
 */
function applyPriceChanges(lines: readonly CartLine[], variants: readonly Variant[]): CartLine[] {
  return lines.map(line => {
    const changed = variants.find(variant => variant.id === line.variant)
    if (changed === undefined) return line

    const updated: CartLine = { ...line, expected_unit_price: changed.price }
    if (!changed.is_active) updated.unavailable = true
    return updated
  })
}

/**
 * After a `not_sellable` error: marks every line whose variant id is in `ids`
 * as unavailable and leaves the other lines untouched.
 */
function markUnavailable(lines: readonly CartLine[], ids: readonly number[]): CartLine[] {
  const missing = new Set(ids)
  return lines.map(line => (missing.has(line.variant) ? { ...line, unavailable: true } : line))
}
