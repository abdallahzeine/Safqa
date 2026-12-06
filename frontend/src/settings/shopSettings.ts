import type { CommandInput, CommandOutput } from '../api/contracts.ts'
import type { Language } from '../i18n/types.ts'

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
  /** Minutes without activity before the till locks: 1 to 60. */
  idleLockMinutes: number
}

/** The keys `settings_save` accepts, with Rust's names. */
export type SettingsValues = CommandInput<'settings_save'>['values']

type SettingRows = readonly Pick<CommandOutput<'settings_get'>[number], 'key' | 'value'>[]

function isLanguage(value: string | null | undefined): value is Language {
  return value === 'ar' || value === 'en'
}

// The same rule as Rust: whole minutes from 1 to 60 without a leading zero, else 10.
function readIdleMinutes(value: string | undefined): number {
  return value !== undefined && /^(?:[1-9]|[1-5]\d|60)$/.test(value) ? Number(value) : 10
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
  return changes
}

/** The language to show: the cashier's saved local choice, then the shop setting, then Arabic. */
export function pickLanguage(local: string | null, settings: ShopSettings | null): Language {
  if (isLanguage(local)) return local
  return settings?.language ?? 'ar'
}
