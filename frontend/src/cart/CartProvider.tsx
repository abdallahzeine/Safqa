import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import type { Product, Variant } from '../api/client'
import type { CartLine, CheckoutDraft } from '../utils/checkout'
import { createCartPersistence } from '../utils/cartPersistence'
import type { CartDraftOwner, CartDraftStorage } from '../utils/cartPersistence'
import { cartTotalsWithinLimit } from '../utils/money'

/** The most of one size a single sale line can hold (Rust's limit). */
const MAX_QUANTITY = 100_000

// What the first versions of the app kept in localStorage. Nothing reads these now.
const OLD_KEYS = ['safqa.cart', 'safqa.checkout_draft']

const EMPTY_DRAFT: CheckoutDraft = {
  method: 'cash',
  checkoutOpen: false,
  checkoutStatus: 'paid',
  payAmount: '',
  received: '',
  partReceived: '',
  customerName: '',
  clientReference: '',
  note: '',
}

interface CartState {
  lines: CartLine[]
  draft: CheckoutDraft
}

const EMPTY: CartState = { lines: [], draft: EMPTY_DRAFT }

export type CartLinesChange =
  | { kind: 'set'; change: CartLine[] | ((lines: CartLine[]) => CartLine[]) }
  | { kind: 'qty'; variant: number; quantity: number }
  | { kind: 'add'; product: Product; variant: Variant; quantity?: number }
  | { kind: 'clear' }

/** Applies a cart line change, refusing any result whose line or cart total exceeds MAX_CENTS. */
// eslint-disable-next-line react-refresh/only-export-components
export function nextCartLines(
  current: CartLine[],
  action: CartLinesChange,
): { lines: CartLine[]; tooLarge: boolean; accepted: boolean } {
  let candidate: CartLine[]
  switch (action.kind) {
    case 'clear':
      return { lines: [], tooLarge: false, accepted: true }
    case 'set':
      candidate = typeof action.change === 'function' ? action.change(current) : action.change
      break
    case 'qty': {
      const capped = Math.min(action.quantity, MAX_QUANTITY)
      candidate =
        capped <= 0
          ? current.filter(line => line.variant !== action.variant)
          : current.map(line => (line.variant === action.variant ? { ...line, quantity: capped } : line))
      break
    }
    case 'add': {
      const { product, variant, quantity = 1 } = action
      const existing = current.find(line => line.variant === variant.id)
      if (existing) {
        return nextCartLines(current, { kind: 'qty', variant: variant.id, quantity: existing.quantity + quantity })
      }
      candidate = [
        ...current,
        {
          variant: variant.id,
          quantity: Math.min(quantity, MAX_QUANTITY),
          expected_unit_price: variant.price,
          product: product.id,
          product_name: product.name,
          variant_name: variant.name,
        },
      ]
      break
    }
  }
  if (!cartTotalsWithinLimit(candidate)) {
    return { lines: current, tooLarge: true, accepted: false }
  }
  return { lines: candidate, tooLarge: false, accepted: true }
}

export interface CartValue {
  lines: readonly CartLine[]
  /** What the cashier has typed in the checkout dialog. `clientReference` is the sale being paid right now ('' if none). */
  draft: CheckoutDraft
  /** Puts one more of a size in the cart. Lines already in the cart keep the price they were added at. */
  add: (product: Product, variant: Variant, quantity?: number) => void
  /** Sets a line's quantity. Zero or less removes the line. */
  setQty: (variant: number, quantity: number) => void
  remove: (variant: number) => void
  /** Replaces all lines (after `applyPriceChanges`). Pass a function to build on the newest lines. */
  setLines: (lines: CartLine[] | ((lines: CartLine[]) => CartLine[])) => void
  setDraft: (change: Partial<CheckoutDraft> | ((draft: CheckoutDraft) => CheckoutDraft)) => void
  /** Empties the cart and the checkout dialog. With a reference: only if that sale is the one being paid. */
  clear: (onlyForReference?: string) => void
  /** True when the cart could not be saved, so closing the app would lose it. */
  persistWarning: boolean
  /** True after a cart change was refused because a line or cart total would exceed MAX_CENTS. */
  tooLarge: boolean
  dismissTooLarge: () => void
}

const CartContext = createContext<CartValue | null>(null)

function forgetOldKeys(): void {
  for (const key of OLD_KEYS) {
    try {
      localStorage.removeItem(key)
    } catch {
      /* storage not available: nothing to remove */
    }
  }
}

function browserStorage(): CartDraftStorage | undefined {
  return localStorage
}

type Persistence = ReturnType<typeof createCartPersistence>

function loadInitial(persistence: Persistence): { state: CartState; warning: boolean } {
  const loaded = persistence.load()
  if (loaded.kind === 'loaded') {
    // The Pay panel comes back as the cashier left it, with the same choice and typed cash. Not when a
    // sale request is outstanding (it has a reference): the panel would cover the pending-sale banner.
    const { checkout } = loaded.draft
    const draft = { ...checkout, checkoutOpen: checkout.checkoutOpen && checkout.clientReference === '' }
    return { state: { lines: loaded.draft.lines, draft }, warning: false }
  }
  // 'missing' is a cashier with no saved cart. Anything else means the saved cart could not be read.
  return { state: EMPTY, warning: loaded.kind !== 'missing' }
}

/**
 * One cart per cashier. It is read from and saved to `safqa.cart.v2:<dataset>:<user>` on every
 * change, so it survives a restart and a log out. Render it with `key` set to the owner so a
 * different cashier gets a fresh provider.
 */
export function CartProvider({ owner, children }: { owner: CartDraftOwner; children: ReactNode }) {
  const [persistence] = useState(() => createCartPersistence(owner, browserStorage))
  const [initial] = useState(() => loadInitial(persistence))
  const [state, setState] = useState<CartState>(initial.state)
  const [persistWarning, setPersistWarning] = useState(initial.warning)
  const [tooLarge, setTooLarge] = useState(false)
  // The newest state, so two quick changes in a row both build on the latest one.
  const latest = useRef(initial.state)

  useEffect(forgetOldKeys, [])

  const commit = useCallback(
    (requested: CartState) => {
      // An empty cart has nothing to remember, not even a half-typed checkout.
      const next = requested.lines.length === 0 ? EMPTY : requested
      latest.current = next
      setState(next)
      const result =
        next.lines.length === 0
          ? persistence.remove()
          : persistence.save({ lines: next.lines, checkout: next.draft })
      setPersistWarning(result.kind !== 'saved' && result.kind !== 'removed' && result.kind !== 'missing')
    },
    [persistence],
  )

  const applyLines = useCallback(
    (action: CartLinesChange) => {
      const result = nextCartLines(latest.current.lines, action)
      setTooLarge(result.tooLarge)
      if (!result.accepted) return
      if (action.kind === 'clear') commit(EMPTY)
      else commit({ ...latest.current, lines: result.lines })
    },
    [commit],
  )

  const setLines = useCallback(
    (change: CartLine[] | ((lines: CartLine[]) => CartLine[])) => applyLines({ kind: 'set', change }),
    [applyLines],
  )

  const setQty = useCallback(
    (variant: number, quantity: number) => applyLines({ kind: 'qty', variant, quantity }),
    [applyLines],
  )

  const add = useCallback(
    (product: Product, variant: Variant, quantity = 1) => applyLines({ kind: 'add', product, variant, quantity }),
    [applyLines],
  )

  const remove = useCallback((variant: number) => setQty(variant, 0), [setQty])

  const setDraft = useCallback(
    (change: Partial<CheckoutDraft> | ((draft: CheckoutDraft) => CheckoutDraft)) => {
      const { draft } = latest.current
      const next = typeof change === 'function' ? change(draft) : { ...draft, ...change }
      if (next !== draft) commit({ ...latest.current, draft: next })
    },
    [commit],
  )

  const clear = useCallback(
    (onlyForReference?: string) => {
      if (onlyForReference !== undefined && latest.current.draft.clientReference !== onlyForReference) return
      applyLines({ kind: 'clear' })
    },
    [applyLines],
  )

  const dismissTooLarge = useCallback(() => setTooLarge(false), [])

  const value = useMemo<CartValue>(
    () => ({
      lines: state.lines,
      draft: state.draft,
      add,
      setQty,
      remove,
      setLines,
      setDraft,
      clear,
      persistWarning,
      tooLarge,
      dismissTooLarge,
    }),
    [state, add, setQty, remove, setLines, setDraft, clear, persistWarning, tooLarge, dismissTooLarge],
  )

  return <CartContext.Provider value={value}>{children}</CartContext.Provider>
}

// The hook lives here beside its provider, so Fast Refresh warns about the extra export.
// eslint-disable-next-line react-refresh/only-export-components
export function useCart(): CartValue {
  const ctx = useContext(CartContext)
  if (!ctx) throw new Error('useCart must be used within CartProvider')
  return ctx
}
