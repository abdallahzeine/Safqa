import { dayEndPattern, type CommandInput, type CommandOutput } from '../api/contracts.ts'
import type { Language } from '../i18n/types.ts'

/** The zone a shop uses until the owner picks another one. The same as Rust's default. */
export const DEFAULT_TIME_ZONE = 'Asia/Damascus'

/** The shop settings the screens use, already cleaned up. */
export interface ShopSettings {
  shopName: string
  language: Language
  currency: string
  receiptHeader: string
  receiptFooter: string
  printerName: string
  paperWidth: '58' | '80'
  autoPrint: boolean
  /** Minutes without activity before the till locks: 1 to 60, or 0 for never. */
  idleLockMinutes: number
  /** The one IANA zone every screen, receipt and report uses, such as "Asia/Damascus". */
  timeZone: string
  /** When the business day ends, "HH:MM" from "00:00" to "06:00". Sales before it count as the day before. */
  dayEndsAt: string
}

/** The keys `settings_save` accepts, with Rust's names. */
export type SettingsValues = CommandInput<'settings_save'>['values']

type SettingRows = readonly Pick<CommandOutput<'settings_get'>[number], 'key' | 'value'>[]

function isLanguage(value: string | null | undefined): value is Language {
  return value === 'ar' || value === 'en'
}

const DEFAULT_IDLE_MINUTES = 10

// The same rule as Rust: whole minutes from 0 (off) to 60 without a leading zero, else 10.
function readIdleMinutes(value: string | undefined): number {
  return value !== undefined && /^(?:[1-5]?\d|60)$/.test(value) ? Number(value) : DEFAULT_IDLE_MINUTES
}

/** The minutes to offer when the owner turns the automatic lock on again. */
export function minutesWhenOn(before: number | null, saved: number): number {
  const usable = [before, saved].find(minutes => minutes !== null && Number.isInteger(minutes) && minutes >= 1 && minutes <= 60)
  return usable ?? DEFAULT_IDLE_MINUTES
}

// A zone name this browser can format with. Rust has already checked it against its own list.
function readTimeZone(value: string | undefined): string {
  if (value === undefined) return DEFAULT_TIME_ZONE
  try {
    new Intl.DateTimeFormat('en', { timeZone: value })
    return value
  } catch {
    return DEFAULT_TIME_ZONE
  }
}

// The same rule as Rust: "HH:MM" from "00:00" to "06:00", else "00:00".
function readDayEnd(value: string | undefined): string {
  return value !== undefined && dayEndPattern.test(value) ? value : '00:00'
}

/** `settings_get` rows to ShopSettings. A missing or invalid key gets its default. */
export function readShopSettings(list: SettingRows): ShopSettings {
  const stored = new Map(list.map(row => [row.key, row.value]))
  const shopName = stored.get('shop_name') ?? ''
  const language = stored.get('language')
  const currency = stored.get('currency') ?? ''

  return {
    shopName: shopName.trim() === '' ? 'Safqa' : shopName,
    language: isLanguage(language) ? language : 'ar',
    currency: currency.trim() === '' ? 'SYP' : currency,
    receiptHeader: stored.get('receipt_header') ?? '',
    receiptFooter: stored.get('receipt_footer') ?? '',
    printerName: stored.get('printer_name') ?? '',
    paperWidth: stored.get('paper_width') === '58' ? '58' : '80',
    autoPrint: stored.get('auto_print') === '1',
    idleLockMinutes: readIdleMinutes(stored.get('idle_lock_minutes')),
    timeZone: readTimeZone(stored.get('time_zone')),
    dayEndsAt: readDayEnd(stored.get('day_ends_at')),
  }
}

/** Only the keys the form changed, written with Rust's names and values. */
export function settingsChanges(before: ShopSettings, form: ShopSettings): SettingsValues {
  const changes: SettingsValues = {}
  if (form.shopName !== before.shopName) changes.shop_name = form.shopName
  if (form.language !== before.language) changes.language = form.language
  if (form.currency !== before.currency) changes.currency = form.currency
  if (form.receiptHeader !== before.receiptHeader) changes.receipt_header = form.receiptHeader
  if (form.receiptFooter !== before.receiptFooter) changes.receipt_footer = form.receiptFooter
  if (form.printerName !== before.printerName) changes.printer_name = form.printerName
  if (form.paperWidth !== before.paperWidth) changes.paper_width = form.paperWidth
  if (form.autoPrint !== before.autoPrint) changes.auto_print = form.autoPrint ? '1' : '0'
  if (form.idleLockMinutes !== before.idleLockMinutes) changes.idle_lock_minutes = String(form.idleLockMinutes)
  if (form.timeZone !== before.timeZone) changes.time_zone = form.timeZone
  if (form.dayEndsAt !== before.dayEndsAt) changes.day_ends_at = form.dayEndsAt
  return changes
}

/** The zones to pick from, as the browser lists them. A saved zone the browser does not list stays at the top. */
export function timeZoneChoices(current: string): string[] {
  const zones = Intl.supportedValuesOf('timeZone')
  return zones.includes(current) ? zones : [current, ...zones]
}

/** "00:00", "00:30" ... "06:00". A saved time between them, such as "01:15", is kept in its place. */
export function dayEndChoices(current: string): string[] {
  const halfHours = Array.from({ length: 13 }, (_, step) => `${String(Math.floor(step / 2)).padStart(2, '0')}:${step % 2 === 0 ? '00' : '30'}`)
  return halfHours.includes(current) ? halfHours : [...halfHours, current].sort()
}

/** The language to show: the cashier's saved local choice, then the shop setting, then Arabic. */
export function pickLanguage(local: string | null, settings: ShopSettings | null): Language {
  if (isLanguage(local)) return local
  return settings?.language ?? 'ar'
}
