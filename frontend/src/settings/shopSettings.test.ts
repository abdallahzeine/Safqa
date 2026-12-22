import { expect, test } from 'vitest'
import { DEFAULT_TIME_ZONE, dayEndChoices, minutesWhenOn, pickLanguage, readShopSettings, settingsChanges, timeZoneChoices } from './shopSettings'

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
    idleLockMinutes: 10,
    timeZone: 'Asia/Damascus',
    dayEndsAt: '00:00',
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
    idleLockMinutes: 10,
    timeZone: 'Asia/Damascus',
    dayEndsAt: '00:00',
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

test('the idle lock time is whole minutes from 1 to 60, or 0 for off, 10 by default, and is saved as text', () => {
  const read = (value: string) => readShopSettings([{ key: 'idle_lock_minutes', value }]).idleLockMinutes
  expect(read('5')).toBe(5)
  expect(read('60')).toBe(60)
  expect(read('0')).toBe(0)
  for (const bad of ['00', '61', '1.5', 'ten', '']) expect(read(bad)).toBe(10)
  const before = readShopSettings([])
  expect(settingsChanges(before, { ...before, idleLockMinutes: 15 })).toEqual({ idle_lock_minutes: '15' })
  expect(settingsChanges(before, { ...before, idleLockMinutes: 0 })).toEqual({ idle_lock_minutes: '0' })
})

test('turning the automatic lock on brings back the minutes from before, else the saved ones, else 10', () => {
  expect(minutesWhenOn(25, 5)).toBe(25)
  expect(minutesWhenOn(null, 5)).toBe(5)
  expect(minutesWhenOn(null, 0)).toBe(10)
  expect(minutesWhenOn(Number.NaN, 0)).toBe(10)
  expect(minutesWhenOn(99, 5)).toBe(5)
})

test('the shop time zone is a zone name the browser knows, Asia/Damascus when missing or unknown', () => {
  const read = (value: string) => readShopSettings([{ key: 'time_zone', value }]).timeZone
  expect(DEFAULT_TIME_ZONE).toBe('Asia/Damascus')
  expect(readShopSettings([]).timeZone).toBe(DEFAULT_TIME_ZONE)
  expect(read('America/New_York')).toBe('America/New_York')
  expect(read('UTC')).toBe('UTC')
  for (const bad of ['Mars/Base', '', 'not a zone']) expect(read(bad)).toBe(DEFAULT_TIME_ZONE)
  const before = readShopSettings([])
  expect(settingsChanges(before, { ...before, timeZone: 'Europe/Paris' })).toEqual({ time_zone: 'Europe/Paris' })
})

test('the day end is HH:MM from 00:00 to 06:00, 00:00 when missing or invalid', () => {
  const read = (value: string) => readShopSettings([{ key: 'day_ends_at', value }]).dayEndsAt
  expect(readShopSettings([]).dayEndsAt).toBe('00:00')
  for (const good of ['00:00', '01:30', '01:15', '05:59', '06:00']) expect(read(good)).toBe(good)
  for (const bad of ['06:01', '07:00', '6:00', '24:00', '01:60', '0100', '01:5', '١٠:٠٠', '']) expect(read(bad)).toBe('00:00')
  const before = readShopSettings([])
  expect(settingsChanges(before, { ...before, dayEndsAt: '02:00' })).toEqual({ day_ends_at: '02:00' })
})

test('unchanged time zone and day end are not sent', () => {
  const before = readShopSettings([
    { key: 'time_zone', value: 'Asia/Beirut' },
    { key: 'day_ends_at', value: '03:30' },
  ])
  expect(settingsChanges(before, before)).toEqual({})
  expect(settingsChanges(before, { ...before, shopName: 'Corner' })).toEqual({ shop_name: 'Corner' })
})

test('the time zone list is the browser list, with a saved zone it does not list kept at the top', () => {
  const zones = timeZoneChoices('Asia/Damascus')
  expect(zones).toContain('Asia/Damascus')
  expect(zones).toContain('America/New_York')
  expect(timeZoneChoices('Etc/Saved')).toEqual(['Etc/Saved', ...Intl.supportedValuesOf('timeZone')])
})

test('the day end list runs every half hour from 00:00 to 06:00, with a saved odd time kept in place', () => {
  const standard = dayEndChoices('00:00')
  expect(standard).toHaveLength(13)
  expect(standard.slice(0, 4)).toEqual(['00:00', '00:30', '01:00', '01:30'])
  expect(standard.at(-1)).toBe('06:00')
  expect(dayEndChoices('01:15')).toEqual([...standard.slice(0, 3), '01:15', ...standard.slice(3)])
})
