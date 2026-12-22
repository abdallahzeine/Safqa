import { expect, test } from 'vitest'
import { refusedSetupFields, validateNewShop } from './setupForm'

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

test('a field the core refuses maps to the reason for that box', () => {
  expect(refusedSetupFields({ username: ['x'] })).toEqual({ username: 'bad_username' })
  expect(refusedSetupFields({ shop_name: ['x'] })).toEqual({ shopName: 'shop_name_long' })
  expect(refusedSetupFields({ currency: ['x'] })).toEqual({ currency: 'currency_long' })
  expect(refusedSetupFields({ password: ['x'] })).toEqual({ password: 'password_long' })
  expect(refusedSetupFields({ language: ['x'] })).toEqual({ language: 'invalid' })
})

test('a refusal that names no box of the form marks nothing', () => {
  expect(refusedSetupFields({ input: ['x'] })).toEqual({})
  expect(refusedSetupFields(undefined)).toEqual({})
})
