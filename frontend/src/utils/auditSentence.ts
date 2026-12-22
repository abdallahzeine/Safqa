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

type Change = { from: unknown; to: unknown };

function change(value: unknown): Change | null {
  return value !== null && typeof value === 'object' && 'from' in value && 'to' in value ? (value as Change) : null;
}

const SETTING_KEYS = [
  'shop_name', 'language', 'currency', 'receipt_header', 'receipt_footer',
  'auto_print', 'printer_name', 'paper_width', 'idle_lock_minutes', 'time_zone', 'day_ends_at',
] as const;
type SettingKey = (typeof SETTING_KEYS)[number];

function isSettingKey(value: unknown): value is SettingKey {
  return typeof value === 'string' && (SETTING_KEYS as readonly string[]).includes(value);
}

// One setting value as the owner would say it: "English", "on", "15 minutes".
function settingValue(key: SettingKey, value: string, t: Strings): string {
  const { audit } = t;
  switch (key) {
    case 'language':
      return value === 'en' ? audit.english : value === 'ar' ? audit.arabic : value;
    case 'auto_print':
      return value === '1' ? audit.on : audit.off;
    case 'printer_name':
      return value === '' ? audit.windowsDefault : value;
    case 'paper_width':
      return fill(audit.millimetres, { n: value });
    case 'idle_lock_minutes':
      return value === '0' ? audit.off : t.durations.minutes(Number(value));
    default:
      return value === '' ? audit.empty : value;
  }
}

function settingSentence(details: Record<string, unknown> | null, t: Strings): string {
  const { audit } = t;
  const key = details?.key;
  const to = details?.to;
  if (!isSettingKey(key) || typeof to !== 'string') return audit.settingChangedUnknown;
  const from = details?.from;
  const setting = audit.settingNames[key];
  if (typeof from !== 'string') return fill(audit.settingSet, { setting, to: settingValue(key, to, t) });
  return fill(audit.settingChanged, { setting, from: settingValue(key, from, t), to: settingValue(key, to, t) });
}

function productSentence(details: Record<string, unknown> | null, label: string | null, t: Strings): string | null {
  const { audit } = t;
  const parts: string[] = [];
  const name = change(details?.name);
  if (typeof name?.from === 'string' && typeof name.to === 'string') {
    parts.push(fill(audit.productRenamed, { from: name.from, to: name.to }));
  }
  const category = change(details?.category);
  if (typeof category?.from === 'string' && typeof category.to === 'string') {
    parts.push(fill(audit.productCategoryChanged, {
      label,
      from: category.from || audit.noCategory,
      to: category.to || audit.noCategory,
    }));
  }
  const active = change(details?.is_active);
  if (typeof active?.to === 'boolean') {
    parts.push(fill(active.to ? audit.productTurnedOn : audit.productTurnedOff, { label }));
  }
  return parts.length === 0 ? null : parts.join(audit.separator);
}

function variantSentence(details: Record<string, unknown> | null, t: Strings, formatAmount: (value: unknown) => string | null): string | null {
  const { audit } = t;
  const product = nonEmptyText(details?.product);
  const name = nonEmptyText(details?.name);
  const parts: string[] = [];
  const price = change(details?.price);
  const from = formatAmount(price?.from);
  const to = formatAmount(price?.to);
  if (from && to) parts.push(fill(audit.variantPriceChanged, { product, name, from, to }));
  const renamed = nonEmptyText(details?.renamed_from);
  if (renamed) parts.push(fill(audit.variantRenamed, { product, name, from: renamed }));
  const active = change(details?.is_active);
  if (typeof active?.to === 'boolean') {
    parts.push(fill(active.to ? audit.variantTurnedOnOf : audit.variantTurnedOffOf, { product, name }));
  }
  return parts.length === 0 ? null : parts.join(audit.separator);
}

/** The reason a person typed for an entry, trimmed, or null when its details hold none. */
export function auditReason(details: string): string | null {
  return nonEmptyText(parseAuditDetails(details)?.reason);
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
      if (label && details?.recovery_code_created === true) return named(audit.recoveryCodeMade);
      if (label && details?.password_recovered === true) return named(audit.passwordRecovered);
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
    case 'create/customer':
      return named(audit.customerAdded);
    case 'wrong_password/user': {
      const seconds = details?.wait_seconds;
      return typeof seconds === 'number' && seconds > 0
        ? fill(audit.wrongPasswordWait, { label, seconds: t.durations.seconds(seconds) })
        : named(audit.wrongPassword);
    }
    case 'create/product':
      return named(audit.productAdded);
    case 'update/product':
      return productSentence(details, label, t) ?? named(audit.productUpdated);
    case 'delete/product':
      return named(details?.deactivated === true ? audit.productTurnedOff : audit.productRemoved);
    case 'create/variant': {
      const price = formatAmount(details?.price);
      const product = nonEmptyText(details?.product);
      if (label && product && price) return fill(audit.variantAdded, { name: label, product, price });
      break;
    }
    case 'update/variant': {
      const sentence = variantSentence(details, t, formatAmount);
      if (sentence) return sentence;
      break;
    }
    case 'delete/variant': {
      const product = nonEmptyText(details?.product);
      if (label && product) {
        return fill(details?.deactivated === true ? audit.variantTurnedOffOf : audit.variantRemovedOf, { name: label, product });
      }
      return named(details?.deactivated === true ? audit.variantTurnedOff : audit.variantRemoved);
    }
    case 'update/setting':
      return settingSentence(details, t);
    case 'create/register_session': {
      const difference = signedMoneySchema.safeParse(details?.opening_difference);
      return difference.success && difference.data !== '0.00'
        ? fill(audit.drawerOpenedWithDifference, { amount: audit.formatAmount(difference.data) })
        : audit.drawerOpened;
    }
    case 'update/register_session': {
      const from = formatAmount(details?.counted_before);
      const to = formatAmount(details?.counted);
      return details?.count_fix === true && from && to
        ? fill(audit.drawerCountFixed, { label, from, to })
        : audit.drawerClosed;
    }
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
