import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useMemo,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import {
  activeVariants,
  type Product,
  type ProductVariant,
} from '../api/client.ts';
import { round2, sumAmounts } from './saleMath.ts';

export interface CartLine {
  product: Product;
  variant: ProductVariant;
  quantity: number;
}

export type PayMethod = 'cash' | 'card' | 'other';
export type CheckoutStatus = 'paid' | 'partial' | 'debt';

export interface CheckoutDraft {
  method: PayMethod;
  checkoutOpen: boolean;
  checkoutStatus: CheckoutStatus;
  payAmount: string;
  customerName: string;
  clientReference: string;
  note: string;
}

export const DEFAULT_CHECKOUT_DRAFT: CheckoutDraft = {
  method: 'cash',
  checkoutOpen: false,
  checkoutStatus: 'paid',
  payAmount: '0.00',
  customerName: '',
  clientReference: '',
  note: '',
};

export const CART_STORAGE_KEY = 'safqa.cart';
export const CHECKOUT_STORAGE_KEY = 'safqa.checkout_draft';

function resolveStorage(storage?: Storage): Storage | null {
  if (storage) return storage;
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      return window.localStorage;
    }
  } catch {
    /* storage access denied / restricted */
  }
  return null;
}

export function loadStoredCart(storage?: Storage): CartLine[] {
  try {
    const s = resolveStorage(storage);
    if (!s) return [];
    const raw = s.getItem(CART_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    const candidateList = Array.isArray(parsed)
      ? parsed
      : typeof parsed === 'object' && parsed !== null && Array.isArray((parsed as Record<string, unknown>).lines)
        ? (parsed as Record<string, unknown>).lines
        : null;
    if (!candidateList || !Array.isArray(candidateList)) return [];

    const validLines: CartLine[] = [];
    for (const item of candidateList) {
      if (
        typeof item === 'object' &&
        item !== null &&
        typeof item.quantity === 'number' &&
        item.quantity > 0 &&
        typeof item.product === 'object' &&
        item.product !== null &&
        typeof item.product.id === 'number' &&
        typeof item.variant === 'object' &&
        item.variant !== null &&
        typeof item.variant.id === 'number'
      ) {
        validLines.push({
          product: item.product,
          variant: item.variant,
          quantity: item.quantity,
        });
      }
    }
    return validLines;
  } catch {
    return [];
  }
}

export function saveStoredCart(lines: CartLine[], storage?: Storage): void {
  try {
    const s = resolveStorage(storage);
    if (!s) return;
    if (lines.length === 0) {
      s.removeItem(CART_STORAGE_KEY);
    } else {
      s.setItem(CART_STORAGE_KEY, JSON.stringify(lines));
    }
  } catch {
    /* storage unavailable or quota exceeded */
  }
}

export function loadStoredCheckoutDraft(storage?: Storage): CheckoutDraft | null {
  try {
    const s = resolveStorage(storage);
    if (!s) return null;
    const raw = s.getItem(CHECKOUT_STORAGE_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== 'object' || parsed === null) return null;
    const record = parsed as Record<string, unknown>;
    const method: PayMethod =
      record.method === 'card' || record.method === 'other' ? record.method : 'cash';
    const checkoutStatus: CheckoutStatus =
      record.checkoutStatus === 'partial' || record.checkoutStatus === 'debt'
        ? record.checkoutStatus
        : 'paid';
    return {
      method,
      checkoutOpen: typeof record.checkoutOpen === 'boolean' ? record.checkoutOpen : false,
      checkoutStatus,
      payAmount: typeof record.payAmount === 'string' ? record.payAmount : '0.00',
      customerName: typeof record.customerName === 'string' ? record.customerName : '',
      clientReference: typeof record.clientReference === 'string' ? record.clientReference : '',
      note: typeof record.note === 'string' ? record.note : '',
    };
  } catch {
    return null;
  }
}

export function saveStoredCheckoutDraft(draft: CheckoutDraft, storage?: Storage): void {
  try {
    const s = resolveStorage(storage);
    if (!s) return;
    s.setItem(CHECKOUT_STORAGE_KEY, JSON.stringify(draft));
  } catch {
    /* ignore */
  }
}

export function clearStoredCheckoutDraft(storage?: Storage): void {
  try {
    const s = resolveStorage(storage);
    if (!s) return;
    s.removeItem(CHECKOUT_STORAGE_KEY);
  } catch {
    /* ignore */
  }
}

export function applyChangeQty(
  lines: CartLine[],
  variant: ProductVariant,
  product: Product,
  delta: number,
): CartLine[] {
  const existing = lines.find((l) => l.variant.id === variant.id);
  if (!existing) {
    return delta > 0 ? [...lines, { product, variant, quantity: delta }] : lines;
  }
  const next = existing.quantity + delta;
  if (next <= 0) {
    return lines.filter((l) => l.variant.id !== variant.id);
  }
  return lines.map((l) => (l.variant.id === variant.id ? { ...l, quantity: next } : l));
}

export function applyChangeQtyByProduct(
  lines: CartLine[],
  product: Product,
  delta: number,
): CartLine[] {
  const actives = activeVariants(product);
  if (actives.length === 1) {
    return applyChangeQty(lines, actives[0], product, delta);
  }
  // Multi-variant products have no single variant to adjust.
  // Callers must use applyChangeQty/changeQty with an explicit variant.id
  // so steppers only ever mutate one variant line. No first-match fallback.
  return lines;
}

export function applyRemoveLine(lines: CartLine[], variantId: number): CartLine[] {
  return lines.filter((l) => l.variant.id !== variantId);
}

export function calculateTotal(lines: readonly CartLine[]): number {
  return round2(sumAmounts(lines.map((l) => round2(Number.parseFloat(l.variant.price) * l.quantity))));
}

export function calculateCount(lines: readonly CartLine[]): number {
  return lines.reduce((sum, l) => sum + l.quantity, 0);
}

export interface CartStore {
  getCart(): CartLine[];
  getSnapshot(): CartLine[];
  setCart(updater: CartLine[] | ((prev: CartLine[]) => CartLine[])): void;
  changeQty(variant: ProductVariant, product: Product, delta: number): void;
  changeQtyByProduct(product: Product, delta: number): void;
  removeLine(variantId: number): void;
  clearCart(): void;
  getTotal(): number;
  getCount(): number;
  getCheckoutDraft(): CheckoutDraft;
  setCheckoutDraft(updater: Partial<CheckoutDraft> | ((prev: CheckoutDraft) => CheckoutDraft)): void;
  resetCheckoutDraft(): void;
  subscribe(listener: () => void): () => void;
}

export function createCartStore(storage?: Storage): CartStore {
  let cart: CartLine[] = loadStoredCart(storage);
  let checkoutDraft: CheckoutDraft =
    loadStoredCheckoutDraft(storage) ?? { ...DEFAULT_CHECKOUT_DRAFT };
  const listeners = new Set<() => void>();

  function notify() {
    for (const listener of listeners) {
      try {
        listener();
      } catch (err) {
        console.error('CartStore listener error:', err);
      }
    }
  }

  function commit(nextCart: CartLine[]) {
    cart = nextCart;
    saveStoredCart(cart, storage);
    notify();
  }

  function commitDraft(nextDraft: CheckoutDraft) {
    checkoutDraft = nextDraft;
    saveStoredCheckoutDraft(checkoutDraft, storage);
    notify();
  }

  if (typeof window !== 'undefined' && window.addEventListener && !storage) {
    try {
      window.addEventListener('storage', (e) => {
        if (e.key === CART_STORAGE_KEY) {
          cart = loadStoredCart();
          notify();
        }
        if (e.key === CHECKOUT_STORAGE_KEY) {
          checkoutDraft = loadStoredCheckoutDraft() ?? { ...DEFAULT_CHECKOUT_DRAFT };
          notify();
        }
      });
    } catch {
      /* ignore */
    }
  }

  return {
    getCart: () => cart,
    getSnapshot: () => cart,
    setCart: (updater) => {
      const next = typeof updater === 'function' ? updater(cart) : updater;
      commit(next);
    },
    changeQty: (variant, product, delta) => {
      commit(applyChangeQty(cart, variant, product, delta));
    },
    changeQtyByProduct: (product, delta) => {
      commit(applyChangeQtyByProduct(cart, product, delta));
    },
    removeLine: (variantId) => {
      commit(applyRemoveLine(cart, variantId));
    },
    clearCart: () => {
      commit([]);
      commitDraft({ ...DEFAULT_CHECKOUT_DRAFT });
      clearStoredCheckoutDraft(storage);
    },
    getTotal: () => calculateTotal(cart),
    getCount: () => calculateCount(cart),
    getCheckoutDraft: () => checkoutDraft,
    setCheckoutDraft: (updater) => {
      const next =
        typeof updater === 'function'
          ? updater(checkoutDraft)
          : { ...checkoutDraft, ...updater };
      commitDraft(next);
    },
    resetCheckoutDraft: () => {
      commitDraft({ ...DEFAULT_CHECKOUT_DRAFT });
      clearStoredCheckoutDraft(storage);
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export interface CartContextValue {
  cart: CartLine[];
  total: number;
  cartCount: number;
  cartQtyByVariant: Map<number, number>;
  cartQtyByProduct: Map<number, number>;
  changeQty: (variant: ProductVariant, product: Product, delta: number) => void;
  changeQtyByProduct: (product: Product, delta: number) => void;
  removeLine: (variantId: number) => void;
  clearCart: () => void;
  setCart: (lines: CartLine[] | ((prev: CartLine[]) => CartLine[])) => void;
  checkoutDraft: CheckoutDraft;
  setCheckoutDraft: (
    draft: Partial<CheckoutDraft> | ((prev: CheckoutDraft) => CheckoutDraft),
  ) => void;
  resetCheckoutDraft: () => void;
}

export const defaultCartStore = createCartStore();

export const CartContext = createContext<CartContextValue | null>(null);

export function CartProvider({
  children,
  store = defaultCartStore,
}: {
  children: ReactNode;
  store?: CartStore;
}) {
  const cart = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const checkoutDraft = useSyncExternalStore(store.subscribe, store.getCheckoutDraft);

  const total = useMemo(() => calculateTotal(cart), [cart]);
  const cartCount = useMemo(() => calculateCount(cart), [cart]);

  const cartQtyByVariant = useMemo(
    () => new Map(cart.map((l) => [l.variant.id, l.quantity])),
    [cart],
  );

  const cartQtyByProduct = useMemo(() => {
    const map = new Map<number, number>();
    for (const line of cart) {
      map.set(line.product.id, (map.get(line.product.id) ?? 0) + line.quantity);
    }
    return map;
  }, [cart]);

  const changeQty = useCallback(
    (variant: ProductVariant, product: Product, delta: number) => {
      store.changeQty(variant, product, delta);
    },
    [store],
  );

  const changeQtyByProduct = useCallback(
    (product: Product, delta: number) => {
      store.changeQtyByProduct(product, delta);
    },
    [store],
  );

  const removeLine = useCallback(
    (variantId: number) => {
      store.removeLine(variantId);
    },
    [store],
  );

  const clearCart = useCallback(() => {
    store.clearCart();
  }, [store]);

  const setCart = useCallback(
    (lines: CartLine[] | ((prev: CartLine[]) => CartLine[])) => {
      store.setCart(lines);
    },
    [store],
  );

  const setCheckoutDraft = useCallback(
    (updater: Partial<CheckoutDraft> | ((prev: CheckoutDraft) => CheckoutDraft)) => {
      store.setCheckoutDraft(updater);
    },
    [store],
  );

  const resetCheckoutDraft = useCallback(() => {
    store.resetCheckoutDraft();
  }, [store]);

  const value = useMemo<CartContextValue>(
    () => ({
      cart,
      total,
      cartCount,
      cartQtyByVariant,
      cartQtyByProduct,
      changeQty,
      changeQtyByProduct,
      removeLine,
      clearCart,
      setCart,
      checkoutDraft,
      setCheckoutDraft,
      resetCheckoutDraft,
    }),
    [
      cart,
      total,
      cartCount,
      cartQtyByVariant,
      cartQtyByProduct,
      changeQty,
      changeQtyByProduct,
      removeLine,
      clearCart,
      setCart,
      checkoutDraft,
      setCheckoutDraft,
      resetCheckoutDraft,
    ],
  );

  return createElement(CartContext.Provider, { value }, children);
}

export function useCart(): CartContextValue {
  const ctx = useContext(CartContext);
  if (!ctx) {
    throw new Error('useCart must be used within a CartProvider');
  }
  return ctx;
}
