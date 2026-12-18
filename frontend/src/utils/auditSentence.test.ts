import { expect, test } from 'vitest';
import { ar } from '../i18n/ar';
import { en } from '../i18n/en';
import { auditReason, auditSentence } from './auditSentence';

function sentence(action: string, entity_type: string, details: object, entity_label: string | null = null) {
  return auditSentence({ action, entity_type, entity_label, details: JSON.stringify(details) }, en);
}

test('describes sales, debt payments, drawer opens, and unknown actions', () => {
  expect(sentence('cancel', 'sale', { order_number: 20 })).toBe('cancelled sale #20');
  expect(sentence('payment', 'debt', { amount: '250.25', method: 'cash', remaining: '0.00' }, 'أحمد'))
    .toBe('received 250.25 from أحمد');
  expect(sentence('create', 'register_session', { opening_difference: '-1.50' }))
    .toBe('opened the drawer with an opening difference of -1.50');
  expect(sentence('unknown', 'product', { name: 'Soap', internal: { price_cents: 400000 } }))
    .toBe('changed product Soap');
});

test('describes staff creation, activation changes, password resets, and recovery codes', () => {
  expect(sentence('create', 'user', { username: 'cashier', role: 'user' })).toBe('added user cashier');
  expect(sentence('update', 'user', { is_active: false }, 'temp1')).toBe('turned off user temp1');
  expect(sentence('update', 'user', { is_active: true }, 'temp1')).toBe('turned on user temp1');
  expect(sentence('update', 'user', { password_reset: true }, 'temp1')).toBe('reset the password of temp1');
  expect(sentence('update', 'user', { recovery_code_created: true }, 'owner'))
    .toBe('made a new recovery code for owner');
  expect(sentence('update', 'user', { password_recovered: true }, 'owner'))
    .toBe('reset the password of owner with the recovery code');
});

test('describes catalog changes with old and new values', () => {
  expect(sentence('create', 'product', { name: 'Tea', category: 'Drinks', is_active: true, variants: [] }))
    .toBe('added product Tea');
  expect(sentence('update', 'product', { name: { from: 'Tea', to: 'Green tea' }, category: { from: 'Drinks', to: '' } }, 'Green tea'))
    .toBe('renamed product Tea to Green tea; changed the category of Green tea from Drinks to none');
  expect(sentence('update', 'product', { is_active: { from: true, to: false } }, 'Tea'))
    .toBe('turned off product Tea');
  expect(sentence('create', 'variant', { product: 'Tea', name: 'Large', price: '5.00', is_active: true }))
    .toBe('added size Large to Tea at 5.00');
  expect(sentence('update', 'variant', { product: 'Tea', name: 'Large', price: { from: '4.00', to: '5.00' } }))
    .toBe('changed the price of Tea (Large) from 4.00 to 5.00');
  expect(sentence('update', 'variant', { product: 'Tea', name: 'Big', renamed_from: 'Large', is_active: { from: true, to: false } }))
    .toBe('renamed size Large of Tea to Big; turned off size Big of Tea');
  expect(sentence('delete', 'variant', { product: 'Tea', name: 'Big', price: '2.00', forced: false, deleted: true, deactivated: false }))
    .toBe('removed size Big of Tea');
});

test('describes settings changes in plain words', () => {
  expect(sentence('update', 'setting', { key: 'shop_name', from: 'Test', to: 'Corner' }))
    .toBe('changed the shop name from Test to Corner');
  expect(sentence('update', 'setting', { key: 'idle_lock_minutes', from: null, to: '15' }))
    .toBe('set the idle lock time to 15 minutes');
  expect(sentence('update', 'setting', { key: 'language', from: 'ar', to: 'en' }))
    .toBe('changed the shop language from Arabic to English');
  expect(sentence('update', 'setting', { key: 'auto_print', from: '0', to: '1' }))
    .toBe('changed automatic printing from off to on');
  expect(sentence('update', 'setting', { key: 'printer_name', from: '', to: 'Counter' }))
    .toBe('changed the printer from Windows default to Counter');
  expect(sentence('update', 'setting', { key: 'mystery', from: 'a', to: 'b' }))
    .toBe('changed a setting');
});

test('describes the time zone and day end settings by name', () => {
  expect(sentence('update', 'setting', { key: 'time_zone', from: 'Asia/Damascus', to: 'Europe/London' }))
    .toBe('changed the shop time zone from Asia/Damascus to Europe/London');
  expect(sentence('update', 'setting', { key: 'day_ends_at', from: '00:00', to: '02:00' }))
    .toBe('changed the day end time from 00:00 to 02:00');
});

test('describes fixed drawer counts, new customers, and wrong passwords in English and Arabic', () => {
  expect(
    sentence('update', 'register_session', { count_fix: true, counted_before: '1500.00', counted: '150.00' }, '#1'),
  ).toBe('fixed the count of drawer #1 from 1,500.00 to 150.00');
  expect(sentence('update', 'register_session', { closing_count: '150.00' }, '#1'))
    .toBe('closed the drawer');

  expect(sentence('create', 'customer', { name: 'أبو عمر' }))
    .toBe('added customer أبو عمر');
  expect(
    auditSentence({ action: 'create', entity_type: 'customer', entity_label: null, details: JSON.stringify({ name: 'أبو عمر' }) }, ar),
  ).toBe('أضاف الزبون أبو عمر');

  expect(sentence('wrong_password', 'user', { screen: 'login', failed_attempts: 1 }, 'sara'))
    .toBe('wrong password for sara');
  expect(sentence('wrong_password', 'user', { screen: 'login', failed_attempts: 5, wait_seconds: 30 }, 'sara'))
    .toBe('wrong password for sara; sign-in paused for 30 seconds');
  expect(
    auditSentence(
      { action: 'wrong_password', entity_type: 'user', entity_label: 'sara', details: JSON.stringify({ screen: 'login', failed_attempts: 5, wait_seconds: 30 }) },
      ar,
    ),
  ).toBe('كلمة مرور خاطئة لـ sara؛ أُوقف الدخول 30 ثانية');
  expect(
    auditSentence(
      { action: 'wrong_password', entity_type: 'user', entity_label: 'sara', details: JSON.stringify({ screen: 'unlock', failed_attempts: 1 }) },
      ar,
    ),
  ).toBe('كلمة مرور خاطئة لـ sara');
  expect(
    auditSentence(
      { action: 'update', entity_type: 'register_session', entity_label: '#1', details: JSON.stringify({ count_fix: true, counted_before: '1500.00', counted: '150.00' }) },
      ar,
    ),
  ).toBe(`صحّح المبلغ المعدود للصندوق #1 من ${ar.audit.formatAmount('1500.00')} إلى ${ar.audit.formatAmount('150.00')}`);
});

test('auditReason returns trimmed reason text or null', () => {
  expect(auditReason(JSON.stringify({ reason: '  wrong key  ' }))).toBe('wrong key');
  expect(auditReason(JSON.stringify({}))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: '' }))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: '   ' }))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: 123 }))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: true }))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: null }))).toBeNull();
  expect(auditReason(JSON.stringify({ reason: { text: 'no' } }))).toBeNull();
  expect(auditReason('not json')).toBeNull();
});

test('the log search box and the reason line have their texts in English and Arabic', () => {
  expect(en.audit.searchPlaceholder).toBe('Search by name, order number or reason');
  expect(ar.audit.searchPlaceholder).toBe('ابحث بالاسم أو رقم الطلب أو السبب');
  expect(en.audit.reason).toBe('Reason: {reason}');
  expect(ar.audit.reason).toBe('السبب: {reason}');
});
