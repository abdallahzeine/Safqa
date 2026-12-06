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
}

/** The keys `settings_save` accepts, with Rust's names. */
export type SettingsValues = CommandInput<'settings_save'>['values']

type SettingRows = readonly Pick<CommandOutput<'settings_get'>[number], 'key' | 'value'>[]

function isLanguage(value: string | null | undefined): value is Language {
  return value === 'ar' || value === 'en'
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
  return changes
}

/** The language to show: the cashier's saved local choice, then the shop setting, then Arabic. */
export function pickLanguage(local: string | null, settings: ShopSettings | null): Language {
  if (isLanguage(local)) return local
  return settings?.language ?? 'ar'
}
