import { parseAuditDetails } from '../api/client';
import { signedMoneySchema, wireMoneySchema, type AuditEntry } from '../api/contracts';
import type { Strings } from '../i18n/types';

type SentenceEntry = Pick<AuditEntry, 'action' | 'entity_type' | 'entity_label'> & { details: string };

function nonEmptyText(value: unknown): string | null {
  return typeof value === 'string' ? value.trim() || null : null;
}

function labelInDetails(entity: string, details: Record<string, unknown> | null): string | null {
  switch (entity) {
    case 'sale': {
      const order = details?.order_number;
      if (typeof order === 'number' && Number.isSafeInteger(order) && order > 0) return `#${order}`;
      if (typeof order === 'string' && /^[1-9]\d*$/.test(order)) return `#${order}`;
      return null;
    }
    case 'user':
      return nonEmptyText(details?.username);
    case 'debt': {
      const name = details?.customer_name;
      if (name && typeof name === 'object' && 'to' in name) return nonEmptyText(name.to);
      return nonEmptyText(name);
    }
    default:
      return nonEmptyText(details?.name);
  }
}

function fill(template: string, fields: Record<string, string | null>): string {
  return template.replace(/( ?)\{(\w+)\}/g, (_match, space: string, key: string) => {
    const value = fields[key];
    return value ? space + value : '';
  });
}

export function auditSentence(entry: SentenceEntry, t: Strings): string {
  const { audit } = t;
  const details = parseAuditDetails(entry.details);
  const label = labelInDetails(entry.entity_type, details) ?? nonEmptyText(entry.entity_label);
  const named = (template: string) => fill(template, { label });
  const forCustomer = (template: string) => fill(template, {
    customer: label ? named(audit.forCustomer) : null,
  });
  const formatAmount = (value: unknown) => {
    const amount = wireMoneySchema.safeParse(value);
    return amount.success ? audit.formatAmount(amount.data) : null;
  };

  switch (`${entry.action}/${entry.entity_type}`) {
    case 'create/user':
      return named(audit.userAdded);
    case 'update/user': {
      if (typeof details?.is_active === 'boolean') {
        return named(details.is_active ? audit.userTurnedOn : audit.userTurnedOff);
      }
      if (label && details?.password_reset === true) return named(audit.passwordReset);
      if (label && details?.password_changed === true) return named(audit.passwordChanged);
      const role = details?.role;
      if (label && (role === 'admin' || role === 'user')) {
        return fill(audit.userRoleChanged, { label, role: t.status[role] });
      }
      break;
    }
    case 'create/sale':
      return named(audit.saleSaved);
    case 'return/sale':
      return named(audit.saleReturned);
    case 'cancel/sale':
      return named(audit.saleCancelled);
    case 'payment/sale':
      return named(audit.salePayment);
    case 'update/sale':
      if (details?.cash_attach_missed === true) return named(audit.saleCashMissed);
      break;
    case 'customer_update/customer':
      return named(audit.customerEdited);
    case 'customer_merge/customer':
      return fill(audit.customerMerged, { label, source: nonEmptyText(details?.source_name) });
    case 'debt_payment_move/debt_payment':
      return audit.paymentMoved;
    case 'debt_payment_reverse/debt_payment':
      return audit.paymentReversed;
    case 'create/debt':
      return forCustomer(audit.debtAdded);
    case 'update/debt':
      return forCustomer(details?.cash_attach_missed === true ? audit.debtCashMissed : audit.debtUpdated);
    case 'delete/debt':
      return forCustomer(audit.debtDeleted);
    case 'cancel/debt':
      return forCustomer(audit.debtCancelled);
    case 'payment/debt': {
      const amount = formatAmount(details?.amount);
      if (amount && label) return fill(audit.debtPaymentFrom, { amount, label });
      return forCustomer(audit.debtPayment);
    }
    case 'update/product':
      return named(audit.productUpdated);
    case 'delete/product':
      return named(details?.deactivated === true ? audit.productTurnedOff : audit.productRemoved);
    case 'delete/variant':
      return named(details?.deactivated === true ? audit.variantTurnedOff : audit.variantRemoved);
    case 'create/register_session': {
      const difference = signedMoneySchema.safeParse(details?.opening_difference);
      return difference.success && difference.data !== '0.00'
        ? fill(audit.drawerOpenedWithDifference, { amount: audit.formatAmount(difference.data) })
        : audit.drawerOpened;
    }
    case 'update/register_session':
      return audit.drawerClosed;
    case 'create/register_movement': {
      const amount = formatAmount(details?.amount);
      if (amount && details?.kind === 'cash_in') return fill(audit.cashAdded, { amount });
      if (amount && details?.kind === 'cash_out') return fill(audit.cashRemoved, { amount });
      return audit.cashMoved;
    }
  }

  const entities: Readonly<Record<string, string | undefined>> = audit.entity;
  const entity = Object.hasOwn(entities, entry.entity_type) ? entities[entry.entity_type] : undefined;
  return fill(audit.changed, { entity: entity ?? audit.entity.record, label });
}
