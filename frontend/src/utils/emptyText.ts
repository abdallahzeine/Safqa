import type { PosUser } from '../api/client';
import type { Strings } from '../i18n/types';

/** Every list that can be empty. A new list adds its name here and its text under `empty` in the i18n files. */
export type EmptyPage =
  | 'sales'
  | 'products'
  | 'history'
  | 'debts'
  | 'customerDebts'
  | 'customerPayments'
  | 'users'
  | 'audit'
  | 'registerSessions'
  | 'registerMovements'
  | 'topItems'
  | 'dailyCopies';

export type EmptyName = keyof Strings['empty'];
/** A text key such as `empty.salesNone`; the part after the dot is a key of `t.empty`. */
export type EmptyKey = `empty.${EmptyName}`;

const NONE_YET: Record<Exclude<EmptyPage, 'products'>, EmptyKey> = {
  sales: 'empty.salesNone',
  history: 'empty.historyNone',
  debts: 'empty.debtsNone',
  customerDebts: 'empty.customerDebtsNone',
  customerPayments: 'empty.customerPaymentsNone',
  users: 'empty.usersNone',
  audit: 'empty.auditNone',
  registerSessions: 'empty.registerSessionsNone',
  registerMovements: 'empty.registerMovementsNone',
  topItems: 'empty.topItemsNone',
  dailyCopies: 'empty.dailyCopiesNone',
};

/**
 * Which text an empty list shows. Only a search or filter that the person turned on may blame a filter;
 * otherwise the list is simply empty, and the Sales and Products pages tell the owner and the cashier
 * different things (only the owner can add products). `role` is null when nobody is signed in (Recovery).
 */
export function emptyText(page: EmptyPage, filterOn: boolean, role: PosUser['role'] | null): EmptyKey {
  if (filterOn) return 'empty.noMatch';
  if (page === 'products') return role === 'admin' ? 'empty.productsAddFirst' : 'empty.productsAskOwner';
  if (page === 'sales' && role !== 'admin') return 'empty.salesAskOwner';
  return NONE_YET[page];
}
