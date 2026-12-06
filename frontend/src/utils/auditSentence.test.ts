import { expect, test } from 'vitest';
import { en } from '../i18n/en';
import { auditSentence } from './auditSentence';

function sentence(action: string, entity_type: string, details: object, entity_label: string | null = null) {
  return auditSentence({ action, entity_type, entity_label, details: JSON.stringify(details) }, en);
}

test('names the cancelled sale by its order number', () => {
  expect(sentence('cancel', 'sale', { order_number: 20 })).toBe('cancelled sale #20');
});

test('says whether a user was turned off or on', () => {
  expect(sentence('update', 'user', { is_active: false }, 'temp1')).toBe('turned off user temp1');
  expect(sentence('update', 'user', { is_active: true }, 'temp1')).toBe('turned on user temp1');
});

test('describes a password reset', () => {
  expect(sentence('update', 'user', { password_reset: true }, 'temp1')).toBe('reset the password of temp1');
});

test('names the user who was added', () => {
  expect(sentence('create', 'user', { username: 'cashier', role: 'user' })).toBe('added user cashier');
});

test('shows the amount received and the customer who paid', () => {
  expect(sentence('payment', 'debt', { amount: '250.25', method: 'cash', remaining: '0.00' }, 'أحمد'))
    .toBe('received 250.25 from أحمد');
});

test('describes an unknown action in plain language', () => {
  expect(sentence('unknown', 'product', { name: 'Soap', internal: { price_cents: 400000 } }))
    .toBe('changed product Soap');
});

test('describes the opening difference in the drawer audit', () => {
  expect(sentence('create', 'register_session', { opening_difference: '-1.50' }))
    .toBe('opened the drawer with an opening difference of -1.50');
});
