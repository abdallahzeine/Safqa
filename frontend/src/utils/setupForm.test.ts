import { expect, test } from 'vitest'
import { validateNewShop } from './setupForm'

test('an Arabic shop name is trimmed and the owner password is preserved verbatim', () => {
  const password = ' باب𐩠12 '
  expect(validateNewShop({
    shopName: '  بقالة الياسمين  ',
    language: 'ar',
    currency: ' SYP ',
    username: '  ليلى  ',
    password,
    confirm: password,
  })).toEqual({
    ok: true,
    input: {
      shop_name: 'بقالة الياسمين',
      language: 'ar',
      currency: 'SYP',
      username: 'ليلى',
      password,
    },
  })
})

test('setup reports every invalid field and counts password characters without splitting Unicode', () => {
  expect(validateNewShop({
    shopName: '  ',
    language: 'fr',
    currency: '',
    username: '',
    password: '𐩠𐩡𐩢𐩣𐩤𐩥𐩦',
    confirm: 'different',
  })).toEqual({
    ok: false,
    errors: {
      shopName: 'required',
      language: 'invalid',
      currency: 'required',
      username: 'required',
      password: 'too_short',
      confirm: 'mismatch',
    },
  })
})
