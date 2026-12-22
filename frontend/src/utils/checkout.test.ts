import { expect, test } from 'vitest'
import { apiErrorSchema, parseCommandOutput } from '../api/contracts.ts'
import { DesktopInvokeError } from '../api/desktopInvoke.ts'
import {
  changeDue,
  checkoutResult,
  checkoutStatus,
  checkoutView,
  choiceDraftPatch,
  choiceForKey,
  choiceFromDraft,
  payKeyAction,
  refusalEffect,
  saleInput,
} from './checkout.ts'
import type { CartLine, CheckoutDraft, CheckoutInput, PayChoice, RefusalEffect } from './checkout.ts'

const REFERENCE = '3f2b8c1e-5a47-4d9b-9c3e-7a1d2e4f6b80'

function line(variant: number, price: string, quantity: number): CartLine {
  return {
    variant,
    quantity,
    expected_unit_price: price,
    product: variant,
    product_name: `Product ${variant}`,
    variant_name: 'Regular',
  }
}

const blankDraft: CheckoutDraft = {
  method: 'cash',
  checkoutOpen: true,
  checkoutStatus: 'paid',
  payAmount: '',
  received: '',
  partReceived: '',
  customerName: '',
  clientReference: '',
  note: '',
}

/** A cart of one line worth `total`, the cashier on `choice`, an open drawer and nothing refused. */
function till(
  choice: PayChoice | null,
  total: string,
  draft: Partial<CheckoutDraft> = {},
  rest: Partial<CheckoutInput> = {},
): CheckoutInput {
  return {
    lines: [line(1, total, 1)],
    draft: { ...blankDraft, ...draft },
    choice,
    drawerOpen: true,
    idle: true,
    refusal: { shortCents: null, error: null },
    ...rest,
  }
}

/** The payment part of the sale the till would send, or `null` when it would send nothing. */
function paymentOf(input: CheckoutInput) {
  const sale = saleInput(input, REFERENCE)
  if (sale === null) return null
  return Object.fromEntries(Object.entries(sale).filter(([key]) => key !== 'client_reference' && key !== 'lines'))
}

function reply(duplicate: boolean, cashAttached: boolean | null) {
  return parseCommandOutput('sale_create', {
    sale: {
      id: 1,
      order_number: 1,
      occurred_at: '2026-11-22T10:00:00.000000Z',
      total: '100.00',
      status: 'paid',
      method: 'cash',
      amount_paid: '100.00',
      remaining: '0.00',
      created_by: 1,
      created_by_username: 'owner',
      is_cancelled: false,
      on_credit: false,
      client_reference: REFERENCE,
      notes: '',
      items: [],
      payments: [],
      returns: [],
    },
    duplicate,
    cash_attached: cashAttached,
  })
}

function refused(error: unknown) {
  return new DesktopInvokeError({ kind: 'backend', error: apiErrorSchema.parse(error) })
}

/** The cart after Rust refused the sale. A refusal that does not touch the cart leaves it as it is. */
function cartAfter(effect: RefusalEffect | null, lines: CartLine[]): CartLine[] {
  return effect === null || effect.kind === 'cash_short' ? lines : effect.update(lines)
}

test('the total adds every line price times quantity', () => {
  const lines = [line(1, '100.00', 1), line(2, '2.50', 3)]
  expect(checkoutView(till(null, '0.00', {}, { lines })).totalCents).toBe(10750)
  expect(checkoutView(till(null, '0.00', {}, { lines: [] })).totalCents).toBe(0)
})

test('checkoutStatus compares paid with the total', () => {
  expect(checkoutStatus(10000, 10000)).toBe('paid')
  expect(checkoutStatus(10000, 4000)).toBe('partial')
  expect(checkoutStatus(10000, 0)).toBe('debt')
  expect(checkoutStatus(10000, 12000)).toBe('overpaid')
})

test('the sale keeps the cart order and includes the cash handed over or the customer', () => {
  const cash = till('cash', '0.00', { received: '20.00' }, { lines: [line(7, '5.00', 2), line(3, '1.50', 1)] })
  const cashSale = saleInput(cash, REFERENCE)
  expect(cashSale?.lines.map(l => l.variant)).toEqual([7, 3])
  expect(cashSale?.lines[1]).toEqual({ variant: 3, quantity: 1, expected_unit_price: '1.50' })
  expect(cashSale).toMatchObject({ client_reference: REFERENCE, method: 'cash', amount_paid: '11.50', cash_received: '20.00' })

  const debtSale = saleInput(till('later', '1.50', { customerId: 8 }), REFERENCE)
  expect(debtSale?.customer_id).toBe(8)
})

test('a cart rung up as 3, then 1, then 2 is sent in that order and left as it was', () => {
  const cart = [line(3, '3.00', 1), line(1, '1.00', 2), line(2, '2.00', 1)]
  const sale = saleInput(till('card', '0.00', {}, { lines: cart }), REFERENCE)

  expect(sale?.lines).toEqual([
    { variant: 3, quantity: 1, expected_unit_price: '3.00' },
    { variant: 1, quantity: 2, expected_unit_price: '1.00' },
    { variant: 2, quantity: 1, expected_unit_price: '2.00' },
  ])
  expect(sale).toMatchObject({ method: 'card', amount_paid: '7.00' })
  expect(cart.map(l => l.variant)).toEqual([3, 1, 2])
})

test('checkoutResult prints only new sales when auto-print is on and flags cash outside a shift', () => {
  const settings = { autoPrint: true }

  expect(checkoutResult(reply(false, true), settings, false)).toMatchObject({ shouldPrint: true, note: null })
  expect(checkoutResult(reply(true, true), settings, false).shouldPrint).toBe(false)
  expect(checkoutResult(reply(false, true), settings, true).shouldPrint).toBe(false)
  expect(checkoutResult(reply(false, false), settings, false).note).toBe('outside_shift')
})

test('cash that covers the total shows the change and sends what was paid apart from what was handed over', () => {
  const input = till('cash', '25.00', { received: '30' })
  expect(checkoutView(input)).toMatchObject({ message: { kind: 'change', cents: 500 }, isError: false, canConfirm: true })
  expect(paymentOf(input)).toStrictEqual({ method: 'cash', amount_paid: '25.00', cash_received: '30.00' })

  const large = till('cash', '4000.00', { received: '5000.01' })
  expect(checkoutView(large).message).toEqual({ kind: 'change', cents: 100001 })
  expect(paymentOf(large)).toStrictEqual({ method: 'cash', amount_paid: '4000.00', cash_received: '5000.01' })

  const exact = till('cash', '25.00', { received: '25' })
  expect(checkoutView(exact).message).toEqual({ kind: 'change', cents: 0 })
  expect(checkoutView(exact).canConfirm).toBe(true)
})

test('cash that falls short shows the shortfall and sends nothing', () => {
  const input = till('cash', '4000.00', { received: '3999.99' })
  expect(checkoutView(input)).toMatchObject({ message: { kind: 'short', cents: 1 }, isError: true, canConfirm: false })
  expect(saleInput(input, REFERENCE)).toBeNull()
  expect(checkoutView(till('cash', '150.00', { received: '100' })).message).toEqual({ kind: 'short', cents: 5000 })
})

test('cash with nothing typed asks for no message and sends nothing, and unreadable cash says so', () => {
  const blank = till('cash', '4000.00')
  expect(checkoutView(blank)).toMatchObject({ message: null, isError: false, canConfirm: false })
  expect(saleInput(blank, REFERENCE)).toBeNull()

  for (const received of ['abc', '12.345']) {
    const input = till('cash', '4000.00', { received })
    expect(checkoutView(input), received).toMatchObject({ message: { kind: 'bad_amount', part: false }, canConfirm: false })
    expect(saleInput(input, REFERENCE), received).toBeNull()
  }
})

test('cash typed in Arabic digits reads the same as in Latin digits', () => {
  const input = till('cash', '25.00', { received: '١٠٠' })
  expect(checkoutView(input).message).toEqual({ kind: 'change', cents: 7500 })
  expect(paymentOf(input)).toStrictEqual({ method: 'cash', amount_paid: '25.00', cash_received: '100.00' })
})

test('card pays the full total, asks for no cash and shows the card hint', () => {
  const input = till('card', '4000.00')
  expect(checkoutView(input)).toMatchObject({ message: { kind: 'card_hint' }, isError: false, canConfirm: true })
  expect(paymentOf(input)).toStrictEqual({ method: 'card', amount_paid: '4000.00' })

  // Cash left in either box from an earlier choice is never read.
  const leftOver = till('card', '150.00', { received: '200', partReceived: '100', customerId: 8 })
  expect(checkoutView(leftOver).message).toEqual({ kind: 'card_hint' })
  expect(paymentOf(leftOver)).toStrictEqual({ method: 'card', amount_paid: '150.00' })
})

test('pay later needs a customer and sends zero paid now', () => {
  const nobody = till('later', '4000.00')
  expect(checkoutView(nobody)).toMatchObject({ message: { kind: 'pick_customer' }, isError: false, canConfirm: false })
  expect(saleInput(nobody, REFERENCE)).toBeNull()

  const sara = till('later', '4000.00', { customerId: 8 })
  expect(checkoutView(sara)).toMatchObject({ message: null, isError: false, canConfirm: true })
  expect(paymentOf(sara)).toStrictEqual({ method: 'cash', amount_paid: '0.00', customer_id: 8 })
})

test('part payment needs a customer and a part amount below the total, in cash or by card', () => {
  const sara = { customerId: 8 }

  const nobody = till('part', '4000.00', { payAmount: '1000.00' })
  expect(checkoutView(nobody)).toMatchObject({ message: { kind: 'pick_customer' }, canConfirm: false })
  expect(saleInput(nobody, REFERENCE)).toBeNull()

  const whole = till('part', '4000.00', { ...sara, payAmount: '4000.00' })
  expect(checkoutView(whole)).toMatchObject({ message: { kind: 'part_not_less' }, isError: true, canConfirm: false })
  expect(saleInput(whole, REFERENCE)).toBeNull()

  for (const payAmount of ['0', '12.345']) {
    const input = till('part', '4000.00', { ...sara, payAmount })
    expect(checkoutView(input), payAmount).toMatchObject({ message: { kind: 'bad_amount', part: true }, canConfirm: false })
    expect(saleInput(input, REFERENCE), payAmount).toBeNull()
  }

  expect(paymentOf(till('part', '4000.00', { ...sara, payAmount: '1250.25' })))
    .toStrictEqual({ method: 'cash', amount_paid: '1250.25', customer_id: 8 })
  expect(paymentOf(till('part', '4000.00', { ...sara, payAmount: '1000.00', method: 'card' })))
    .toEqual({ method: 'card', amount_paid: '1000.00', customer_id: 8 })
  expect(paymentOf(till('part', '4000.00', { ...sara, payAmount: '١٬٢٥٠٫٢٥' })))
    .toStrictEqual({ method: 'cash', amount_paid: '1250.25', customer_id: 8 })
})

// A sale of 150.00: the customer pays 50.00 now and puts the other 100.00 on their account.
const partNow = (draft: Partial<CheckoutDraft> = {}) =>
  till('part', '150.00', { customerId: 8, payAmount: '50.00', ...draft })

test('part payment in cash with no cash received typed sends no cash received at all', () => {
  const blank = partNow()
  expect(checkoutView(blank)).toMatchObject({ message: null, isError: false, canConfirm: true })
  expect(paymentOf(blank)).toStrictEqual({ method: 'cash', amount_paid: '50.00', customer_id: 8 })
  // Blank spaces are blank too.
  expect(paymentOf(partNow({ partReceived: '   ' })))
    .toStrictEqual({ method: 'cash', amount_paid: '50.00', customer_id: 8 })
})

test('part payment in cash sends the cash handed over, so the receipt can show the real change', () => {
  const handed = partNow({ partReceived: '100.00' })
  expect(checkoutView(handed).message).toEqual({ kind: 'change', cents: 5000 })
  expect(paymentOf(handed)).toEqual({ method: 'cash', amount_paid: '50.00', cash_received: '100.00', customer_id: 8 })
  // Exact money is a real tender: change 0.00.
  expect(checkoutView(partNow({ partReceived: '50' })).message).toEqual({ kind: 'change', cents: 0 })
  expect(paymentOf(partNow({ partReceived: '50' })))
    .toEqual({ method: 'cash', amount_paid: '50.00', cash_received: '50.00', customer_id: 8 })
  expect(paymentOf(partNow({ partReceived: '١٠٠' })))
    .toEqual({ method: 'cash', amount_paid: '50.00', cash_received: '100.00', customer_id: 8 })
})

test('part payment in cash refuses less cash than the part, and an unreadable amount', () => {
  const short = partNow({ partReceived: '40.00' })
  expect(checkoutView(short)).toMatchObject({ message: { kind: 'short', cents: 1000 }, isError: true, canConfirm: false })
  expect(saleInput(short, REFERENCE)).toBeNull()
  expect(checkoutView(partNow({ partReceived: '49.99' })).message).toEqual({ kind: 'short', cents: 1 })

  for (const partReceived of ['abc', '12.345']) {
    const input = partNow({ partReceived })
    expect(checkoutView(input), partReceived).toMatchObject({ message: { kind: 'bad_amount', part: true }, canConfirm: false })
    expect(saleInput(input, REFERENCE), partReceived).toBeNull()
  }
})

test('part payment by card never sends cash received, even if some is still typed', () => {
  const byCard = partNow({ method: 'card', partReceived: '100.00' })
  expect(checkoutView(byCard)).toMatchObject({ partMethod: 'card', message: null, canConfirm: true })
  expect(paymentOf(byCard)).toStrictEqual({ method: 'card', amount_paid: '50.00', customer_id: 8 })
  // The same for a bad or short value left in the box: card does not read it.
  expect(paymentOf(partNow({ method: 'card', partReceived: '10' })))
    .toStrictEqual({ method: 'card', amount_paid: '50.00', customer_id: 8 })
})

test('cash typed for the full-cash choice never becomes the part payment cash, and the other way round', () => {
  expect(paymentOf(partNow({ received: '200.00' })))
    .toStrictEqual({ method: 'cash', amount_paid: '50.00', customer_id: 8 })
  expect(paymentOf(till('cash', '150.00', { customerId: 8, payAmount: '50.00', received: '200.00', partReceived: '60.00' })))
    .toStrictEqual({ method: 'cash', amount_paid: '150.00', cash_received: '200.00' })
  const wrongBox = till('cash', '150.00', { customerId: 8, payAmount: '50.00', partReceived: '200.00' })
  expect(checkoutView(wrongBox)).toMatchObject({ message: null, canConfirm: false })
  expect(saleInput(wrongBox, REFERENCE)).toBeNull()
})

test('the part amount and the customer are still checked before the cash handed over', () => {
  const noAmount = partNow({ payAmount: '', partReceived: '100' })
  expect(checkoutView(noAmount)).toMatchObject({ message: null, canConfirm: false })
  expect(saleInput(noAmount, REFERENCE)).toBeNull()

  const noRoom = partNow({ payAmount: '150.00', partReceived: '200' })
  expect(checkoutView(noRoom)).toMatchObject({ message: { kind: 'part_not_less' }, canConfirm: false })
  expect(saleInput(noRoom, REFERENCE)).toBeNull()

  // The change still shows, but nothing is sent until a customer is picked.
  const noCustomer = partNow({ customerId: undefined, partReceived: '100' })
  expect(checkoutView(noCustomer)).toMatchObject({ message: { kind: 'change', cents: 5000 }, canConfirm: false })
  expect(saleInput(noCustomer, REFERENCE)).toBeNull()
})

test('the cash preview counts against what is paid now, not against the whole sale', () => {
  // Full cash counts against the total.
  expect(checkoutView(till('cash', '150.00', { received: '200' })).message).toEqual({ kind: 'change', cents: 5000 })
  expect(checkoutView(till('cash', '150.00', { received: '100' })).message).toEqual({ kind: 'short', cents: 5000 })
  // Part + cash counts against the part amount.
  expect(checkoutView(partNow({ partReceived: '100.00' })).message).toEqual({ kind: 'change', cents: 5000 })
  expect(checkoutView(partNow({ partReceived: '40.00' })).message).toEqual({ kind: 'short', cents: 1000 })
  expect(checkoutView(partNow({ partReceived: '50.00' })).message).toEqual({ kind: 'change', cents: 0 })
  // No preview: nothing typed, a part amount that is not valid yet, card, or another choice.
  expect(checkoutView(partNow()).message).toBeNull()
  expect(checkoutView(partNow({ method: 'card', partReceived: '100' })).message).toBeNull()
  expect(checkoutView(partNow({ payAmount: '', partReceived: '100' })).message).toBeNull()
  expect(checkoutView(partNow({ payAmount: '150.00', partReceived: '200' })).message).toEqual({ kind: 'part_not_less' })
  expect(checkoutView(till('later', '150.00', { customerId: 8, received: '200', partReceived: '100' })).message).toBeNull()
})

test('a closed drawer blocks cash but lets card, pay later and part by card through', () => {
  const closed = { drawerOpen: false }
  const cash = till('cash', '25.00', { received: '30' }, closed)
  expect(checkoutView(cash)).toMatchObject({ payDrawerNotice: 'open_drawer', canConfirm: false })
  expect(saleInput(cash, REFERENCE)).toBeNull()

  const partCash = partNow({ partReceived: '100' })
  expect(checkoutView({ ...partCash, ...closed })).toMatchObject({ payDrawerNotice: 'open_drawer', canConfirm: false })
  expect(saleInput({ ...partCash, ...closed }, REFERENCE)).toBeNull()

  const card = till('card', '25.00', {}, closed)
  expect(checkoutView(card)).toMatchObject({ payDrawerNotice: null, canConfirm: true })
  expect(paymentOf(card)).toStrictEqual({ method: 'card', amount_paid: '25.00' })

  const later = till('later', '25.00', { customerId: 8 }, closed)
  expect(checkoutView(later)).toMatchObject({ payDrawerNotice: null, canConfirm: true })

  const partCard = { ...partNow({ method: 'card' }), ...closed }
  expect(checkoutView(partCard)).toMatchObject({ payDrawerNotice: null, canConfirm: true })
  expect(saleInput(partCard, REFERENCE)).not.toBeNull()

  // The same cash sale goes through once a drawer is open.
  expect(checkoutView({ ...cash, drawerOpen: true })).toMatchObject({ payDrawerNotice: null, canConfirm: true })
})

test('the drawer notice shows on the page when the drawer is closed, before anything is chosen', () => {
  expect(checkoutView(till(null, '25.00', {}, { drawerOpen: false }))).toMatchObject({
    pageDrawerNotice: 'open_drawer',
    payDrawerNotice: null,
  })
  expect(checkoutView(till('cash', '25.00', {}, { drawerOpen: false })).pageDrawerNotice).toBe('open_drawer')
  expect(checkoutView(till('cash', '25.00', {}, { drawerOpen: true })).pageDrawerNotice).toBeNull()
  // A drawer Rust has not answered about yet counts as open, so nothing false is shown.
  const unknown = checkoutView(till('cash', '25.00', { received: '30' }, { drawerOpen: null }))
  expect(unknown).toMatchObject({ pageDrawerNotice: null, payDrawerNotice: null, canConfirm: true })
})

test('nothing is confirmed while the till is busy, the cart is empty, a size is unavailable or nothing is chosen', () => {
  const ready = till('card', '25.00')
  expect(checkoutView(ready).canConfirm).toBe(true)

  const busy = { ...ready, idle: false }
  expect(checkoutView(busy)).toMatchObject({ canOpen: false, canConfirm: false })
  expect(saleInput(busy, REFERENCE)).toBeNull()

  const empty = { ...ready, lines: [] }
  expect(checkoutView(empty)).toMatchObject({ canOpen: false, canConfirm: false })
  expect(saleInput(empty, REFERENCE)).toBeNull()

  const unavailable = { ...ready, lines: [{ ...line(1, '25.00', 1), unavailable: true }] }
  expect(checkoutView(unavailable)).toMatchObject({ canOpen: true, canConfirm: false })
  expect(checkoutView(unavailable).message).toBeNull()
  expect(saleInput(unavailable, REFERENCE)).toBeNull()

  const unchosen = till(null, '25.00')
  expect(checkoutView(unchosen)).toMatchObject({ canOpen: true, message: null, isError: false, canConfirm: false })
  expect(saleInput(unchosen, REFERENCE)).toBeNull()
})

test('what Rust refused shows first: a shortfall blocks the sale, any other refusal leaves it open to retry', () => {
  const enough = till('cash', '25.00', { received: '30' })

  const short = { ...enough, refusal: { shortCents: 250, error: null } }
  expect(checkoutView(short)).toMatchObject({ message: { kind: 'short', cents: 250 }, isError: true, canConfirm: false })
  expect(saleInput(short, REFERENCE)).toBeNull()

  const error = { ...enough, refusal: { shortCents: null, error: 'The drawer is closed.' } }
  expect(checkoutView(error)).toMatchObject({
    message: { kind: 'server_error', text: 'The drawer is closed.' },
    isError: true,
    canConfirm: true,
  })
  expect(saleInput(error, REFERENCE)).not.toBeNull()

  expect(checkoutView({ ...enough, refusal: { shortCents: 250, error: 'x' } }).message)
    .toEqual({ kind: 'server_error', text: 'x' })
  // Even the card hint gives way to a refusal.
  expect(checkoutView({ ...till('card', '25.00'), refusal: { shortCents: null, error: 'x' } }).message)
    .toEqual({ kind: 'server_error', text: 'x' })
})

test('the Save button and the sale can never disagree', () => {
  const inputs: CheckoutInput[] = [
    till(null, '25.00'),
    till('cash', '25.00'),
    till('cash', '25.00', { received: '20' }),
    till('cash', '25.00', { received: '30' }),
    till('cash', '25.00', { received: '30' }, { drawerOpen: false }),
    till('cash', '25.00', { received: '30' }, { idle: false }),
    till('cash', '25.00', { received: '30' }, { refusal: { shortCents: 250, error: null } }),
    till('card', '25.00', {}, { drawerOpen: false }),
    till('later', '25.00'),
    till('later', '25.00', { customerId: 8 }),
    partNow(),
    partNow({ partReceived: '40' }),
    partNow({ partReceived: '100', customerId: undefined }),
    partNow({ method: 'card' }),
    { ...till('card', '25.00'), lines: [{ ...line(1, '25.00', 1), unavailable: true }] },
    { ...till('card', '25.00'), lines: [] },
  ]
  for (const [index, input] of inputs.entries()) {
    expect(saleInput(input, REFERENCE) !== null, `input ${index}`).toBe(checkoutView(input).canConfirm)
  }
})

test('picking a choice only sets what the draft records about it, and Part now keeps its method', () => {
  expect(choiceDraftPatch('card', { method: 'cash' })).toEqual({ checkoutStatus: 'paid', method: 'card' })
  expect(choiceDraftPatch('cash', { method: 'card' })).toEqual({ checkoutStatus: 'paid', method: 'cash' })
  expect(choiceDraftPatch('later', { method: 'card' })).toEqual({ checkoutStatus: 'debt', method: 'cash' })
  expect(choiceDraftPatch('part', { method: 'card' })).toEqual({ checkoutStatus: 'partial', method: 'card' })
  expect(choiceDraftPatch('part', { method: 'cash' })).toEqual({ checkoutStatus: 'partial', method: 'cash' })
})

test('keys 1 to 4 pick the choices by key position, so an Arabic keyboard works too', () => {
  expect(choiceForKey({ code: 'Digit1', key: '1' })).toBe('cash')
  expect(choiceForKey({ code: 'Digit2', key: '٢' })).toBe('card')
  expect(choiceForKey({ code: 'Numpad2', key: '2' })).toBe('card')
  expect(choiceForKey({ code: '', key: '2' })).toBe('card')
  expect(choiceForKey({ code: 'Digit3', key: '3' })).toBe('later')
  expect(choiceForKey({ code: 'Numpad4', key: '4' })).toBe('part')
  expect(choiceForKey({ code: 'Digit5', key: '5' })).toBeNull()
  expect(choiceForKey({ code: 'KeyA', key: 'a' })).toBeNull()
})

test('choiceFromDraft restores card and other saved choices', () => {
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'card', received: '' })).toBe('card')
  expect(choiceFromDraft({ checkoutStatus: 'debt', method: 'cash', received: '' })).toBe('later')
  expect(choiceFromDraft({ checkoutStatus: 'partial', method: 'card', received: '' })).toBe('part')
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'cash', received: '30' })).toBe('cash')
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'cash', received: '' })).toBeNull()
})

test('a price_changed refusal updates only the changed size and flags the discontinued size', () => {
  const tea = { ...line(3, '1.50', 2), product_name: 'شاي', variant_name: 'كبير' }
  const oldCoffee = line(6, '3.00', 1)
  const cake = line(7, '2.35', 2)
  const effect = refusalEffect(refused({
    code: 'price_changed',
    message: 'Some prices changed.',
    details: {
      variants: [
        { id: 3, product: 3, name: 'كبير', price: '1.75', is_active: true, sort_order: 1 },
        { id: 6, product: 6, name: 'Regular', price: '3.00', is_active: false, sort_order: 0 },
      ],
    },
  }))
  expect(effect?.kind).toBe('price_changed')

  const updated = cartAfter(effect, [tea, oldCoffee, cake])
  expect(updated).toEqual([
    { ...tea, expected_unit_price: '1.75' },
    { ...oldCoffee, unavailable: true },
    cake,
  ])
  expect(updated[2]).toBe(cake)
  expect(tea.expected_unit_price).toBe('1.50')
  expect(checkoutView(till(null, '0.00', {}, { lines: [updated[0], updated[2]] })).totalCents).toBe(820)
})

test('a not_sellable refusal marks only the listed sizes and leaves the others untouched', () => {
  const a = line(1, '2.00', 1)
  const b = line(2, '3.00', 2)
  const c = line(3, '4.00', 1)
  const effect = refusalEffect(refused({ code: 'not_sellable', message: 'Not for sale.', details: { variants: [2, 3, 99] } }))
  expect(effect?.kind).toBe('not_sellable')

  const updated = cartAfter(effect, [a, b, c])
  expect(updated).toEqual([a, { ...b, unavailable: true }, { ...c, unavailable: true }])
  expect(updated[0]).toBe(a)
  expect(b.unavailable).toBeUndefined()

  // A marked line blocks the sale until it is taken out of the cart.
  const marked = till('card', '0.00', {}, { lines: updated })
  expect(checkoutView(marked).canConfirm).toBe(false)
  expect(checkoutView({ ...marked, lines: [updated[0]] }).canConfirm).toBe(true)
})

test('a not_sellable refusal that names no sizes changes nothing on the cart', () => {
  expect(refusalEffect(refused({ code: 'not_sellable', message: 'Not for sale.' }))).toBeNull()
})

test('a cash_short refusal gives the shortfall in cents and leaves the cart as it is', () => {
  const cart = [line(1, '10.00', 1)]
  const effect = refusalEffect(refused({ code: 'cash_short', message: 'Not enough cash.', details: { short_by: '12.50' } }))
  expect(effect).toEqual({ kind: 'cash_short', shortCents: 1250 })
  expect(cartAfter(effect, cart)).toBe(cart)
})

test('any other failure has no effect on the screen', () => {
  expect(refusalEffect(refused({ code: 'register_required', message: 'Open the drawer.' }))).toBeNull()
  expect(refusalEffect(new DesktopInvokeError({ kind: 'outcome_unknown' }))).toBeNull()
  expect(refusalEffect(new DesktopInvokeError({ kind: 'invalid_response' }))).toBeNull()
  expect(refusalEffect(new Error('boom'))).toBeNull()
  expect(refusalEffect(null)).toBeNull()
})

test('a payment with nothing entered yet is not drawn as an error, a wrong one is', () => {
  const sara = { customerId: 8 }
  expect(checkoutView(till('cash', '25.00', { received: '   ' })).isError).toBe(false)
  expect(checkoutView(till('part', '25.00')).isError).toBe(false)
  expect(checkoutView(till('part', '25.00', sara)).isError).toBe(false)
  expect(checkoutView(till('part', '25.00', { payAmount: '10' })).isError).toBe(false)

  expect(checkoutView(till('cash', '25.00', { received: '20' })).isError).toBe(true)
  expect(checkoutView(till('cash', '25.00', { received: 'abc' })).isError).toBe(true)
  expect(checkoutView(till('part', '25.00', { ...sara, payAmount: '25' })).isError).toBe(true)
  expect(checkoutView(till('part', '25.00', { ...sara, payAmount: 'abc' })).isError).toBe(true)
  expect(checkoutView(partNow({ partReceived: '40' })).isError).toBe(true)
  expect(checkoutView(till('later', '25.00', {}, { refusal: { shortCents: null, error: 'x' } })).isError).toBe(true)
})

test('pay later and part now say what goes on the account, with or without a customer', () => {
  const debt = (input: CheckoutInput) => checkoutView(input).debtCents
  expect(debt(till('later', '121.00'))).toBe(12100)
  expect(debt(till('later', '121.00', { customerId: 8 }))).toBe(12100)
  expect(debt(till('part', '121.00', { payAmount: '50.00' }))).toBe(7100)
  expect(debt(till('part', '121.00', { customerId: 8, payAmount: '50.00', method: 'card' }))).toBe(7100)

  for (const payAmount of ['121.00', '130', '0', '', '  ', 'abc']) {
    expect(debt(till('part', '121.00', { payAmount })), payAmount).toBeNull()
  }
  expect(debt(till('cash', '121.00', { received: '200', payAmount: '50.00' }))).toBeNull()
  expect(debt(till('card', '121.00', { payAmount: '50.00' }))).toBeNull()
  expect(debt(till(null, '121.00'))).toBeNull()
  expect(debt(till('later', '121.00', {}, { lines: [] }))).toBeNull()
})

test('change is due only when the saved sale hands some back', () => {
  expect(changeDue('10.00')).toBe(1000)
  expect(changeDue('0.00')).toBeNull()
  expect(changeDue(null)).toBeNull()
  expect(changeDue(undefined)).toBeNull()
})

function press(key: string, extra: Partial<Parameters<typeof payKeyAction>[0]> = {}) {
  return {
    key,
    code: /^[0-9]$/.test(key) ? `Digit${key}` : key,
    repeat: false,
    defaultPrevented: false,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    shiftKey: false,
    ...extra,
  }
}
const panelClosed = { blocked: false, payOpen: false, inTextField: false }
const panelOpen = { blocked: false, payOpen: true, inTextField: false }

test('F2 opens the Pay panel only while it is closed, even from a text box', () => {
  expect(payKeyAction(press('F2'), panelClosed)).toBe('open_pay')
  expect(payKeyAction(press('F2'), { ...panelClosed, inTextField: true })).toBe('open_pay')
  expect(payKeyAction(press('F2'), panelOpen)).toBe('ignore')
})

test('keys 1 to 4 pick a choice only in the open panel and outside a text box', () => {
  expect(['1', '2', '3', '4'].map(key => payKeyAction(press(key), panelOpen))).toEqual(['cash', 'card', 'later', 'part'])
  expect(payKeyAction(press('1'), panelClosed)).toBeNull()
  expect(payKeyAction(press('1'), { ...panelOpen, inTextField: true })).toBeNull()
  expect(payKeyAction(press('5'), panelOpen)).toBeNull()
})

test('pay keys do nothing while blocked, held down, combined with a modifier or already handled', () => {
  const ignored: Partial<Parameters<typeof payKeyAction>[0]>[] = [
    { repeat: true },
    { defaultPrevented: true },
    { ctrlKey: true },
    { altKey: true },
    { metaKey: true },
    { shiftKey: true },
  ]
  for (const extra of ignored) {
    expect(payKeyAction(press('F2', extra), panelClosed), JSON.stringify(extra)).toBeNull()
    expect(payKeyAction(press('1', extra), panelOpen), JSON.stringify(extra)).toBeNull()
  }
  expect(payKeyAction(press('F2'), { ...panelClosed, blocked: true })).toBeNull()
  expect(payKeyAction(press('1'), { ...panelOpen, blocked: true })).toBeNull()
})
