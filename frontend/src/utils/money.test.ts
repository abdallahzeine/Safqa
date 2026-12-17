import { expect, test } from 'vitest'
import { formatWire, lineTotal, parseMoney, wireToCents } from './money.ts'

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
