import { expect, test } from 'vitest'
import { formatWire, lineTotal, parseMoney, wireToCents } from './money.ts'

test('parseMoney turns typed text into cents', () => {
  expect(parseMoney('12')).toBe(1200)
  expect(parseMoney('12.5')).toBe(1250)
  expect(parseMoney('.5')).toBe(50)
})

test('parseMoney rejects text that is not a valid amount', () => {
  expect(parseMoney('1.234')).toBeNull()
  expect(parseMoney('abc')).toBeNull()
  expect(parseMoney('-1')).toBeNull()
  expect(parseMoney('')).toBeNull()
})

test('parseMoney accepts the maximum and rejects anything above it', () => {
  expect(parseMoney('9999999999.99')).toBe(999999999999)
  expect(parseMoney('10000000000.00')).toBeNull()
})

test('wireToCents reads the format Rust sends', () => {
  expect(wireToCents('125.50')).toBe(12550)
  expect(wireToCents('-5.00')).toBe(-500)
})

test('formatWire writes cents in the format Rust expects', () => {
  expect(formatWire(30)).toBe('0.30')
  expect(formatWire(-500)).toBe('-5.00')
  expect(formatWire(0)).toBe('0.00')
})

test('lineTotal multiplies a wire price by the quantity', () => {
  expect(lineTotal('2.50', 3)).toBe(750)
})
