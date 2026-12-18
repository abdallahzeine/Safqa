import { expect, test } from 'vitest';
import { en } from '../i18n/en';
import { auditSentence } from './auditSentence';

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
