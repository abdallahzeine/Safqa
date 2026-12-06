import { expect, test } from 'vitest'
import { pickLanguage, readShopSettings, settingsChanges } from './shopSettings'

test('legacy settings with missing or invalid values use the shop defaults', () => {
  expect(readShopSettings([
    { key: 'shop_name', value: '  ' },
    { key: 'language', value: 'fr' },
    { key: 'currency', value: '' },
    { key: 'receipt_footer', value: 'شكراً لزيارتكم' },
    { key: 'paper_width', value: '62' },
    { key: 'auto_print', value: 'true' },
  ])).toEqual({
    shopName: 'Safqa',
    language: 'ar',
    currency: 'SYP',
    receiptHeader: '',
    receiptFooter: 'شكراً لزيارتكم',
    printerName: '',
    paperWidth: '80',
    autoPrint: false,
  })
})

test('switching receipt printer and language sends only the changed shop settings', () => {
  const before = readShopSettings([
    { key: 'shop_name', value: 'Corner Shop' },
    { key: 'language', value: 'en' },
    { key: 'currency', value: 'JOD' },
    { key: 'printer_name', value: 'Counter 1' },
    { key: 'paper_width', value: '58' },
    { key: 'auto_print', value: '1' },
  ])
  expect(before).toEqual({
    shopName: 'Corner Shop',
    language: 'en',
    currency: 'JOD',
    printerName: 'Counter 1',
    receiptHeader: '',
    receiptFooter: '',
    paperWidth: '58',
    autoPrint: true,
  })
  expect(settingsChanges(before, {
    ...before,
    language: 'ar',
    printerName: 'Counter 2',
    paperWidth: '80',
    autoPrint: false,
  })).toEqual({
    language: 'ar',
    printer_name: 'Counter 2',
    paper_width: '80',
    auto_print: '0',
  })
  expect(settingsChanges(before, before)).toEqual({})
  expect(pickLanguage('ar', before)).toBe('ar')
  expect(pickLanguage('fr', before)).toBe('en')
  expect(pickLanguage(null, null)).toBe('ar')
})
