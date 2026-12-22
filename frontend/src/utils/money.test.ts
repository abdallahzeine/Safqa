import { expect, test } from 'vitest'
import { formatBox, formatWire, lineTotal, parseMoney, parsePaymentAmount, wireToCents } from './money.ts'

test('parseMoney parses valid amounts up to the limit and rejects invalid input', () => {
  expect(parseMoney('12')).toBe(1200)
  expect(parseMoney('12.5')).toBe(1250)
  expect(parseMoney('.5')).toBe(50)
  expect(parseMoney('9999999999.99')).toBe(999999999999)
  expect(parseMoney('10000000000.00')).toBeNull()
  expect(parseMoney('1.234')).toBeNull()
  expect(parseMoney('abc')).toBeNull()
  expect(parseMoney('-1')).toBeNull()
  expect(parseMoney('')).toBeNull()
})

test('wireToCents and formatWire convert between cents and wire strings', () => {
  expect(wireToCents('125.50')).toBe(12550)
  expect(wireToCents('-5.00')).toBe(-500)
  expect(formatWire(30)).toBe('0.30')
  expect(formatWire(-500)).toBe('-5.00')
  expect(formatWire(0)).toBe('0.00')
})

test('lineTotal multiplies a wire price by the quantity', () => {
  expect(lineTotal('2.50', 3)).toBe(750)
})

test('parseMoney and parsePaymentAmount accept Arabic and Persian digits and reject bad grouping', () => {
  expect(parseMoney('١٠٠')).toBe(10000)
  expect(parseMoney('٢٥٫٥٠')).toBe(2550)
  expect(parseMoney('١٬٢٣٤٫٠٥')).toBe(123405)
  expect(parseMoney('1,5')).toBeNull()
  expect(parseMoney('٢٥٫٥٥٥')).toBeNull()
  expect(parseMoney('١٬٢٣٤٫٠٥ ل.س')).toBe(123405)
  expect(parseMoney('\u061C-٥٫٠٠')).toBeNull()
  expect(parseMoney('۹۹٫۹۹')).toBe(9999)

  expect(parsePaymentAmount('٥٠٫٢٥')).toBe(5025)
  expect(parsePaymentAmount('١٬٢٣٤٫٠٥')).toBe(123405)
  expect(parsePaymentAmount('1,5')).toBeNull()
  expect(parsePaymentAmount('٩٠٠٧١٩٩٢٥٤٧٤٠٩٫٩١')).toBe(9007199254740991)
  expect(parsePaymentAmount('٩٠٠٧١٩٩٢٥٤٧٤٠٩٫٩٢')).toBeNull()
})

test('formatBox writes an amount for an input box without empty zeros, and it reads back the same', () => {
  expect(formatBox(500000)).toBe('5000')
  expect(formatBox(250)).toBe('2.50')
  expect(formatBox(5)).toBe('0.05')
  expect(formatBox(0)).toBe('0')
  expect(formatBox(999999999999)).toBe('9999999999.99')
  expect(parseMoney(formatBox(500000))).toBe(500000)
})
