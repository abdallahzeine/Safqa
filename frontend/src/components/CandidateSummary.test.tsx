import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { DEFAULT_TIME_ZONE } from '../settings/shopSettings'
import { formatDateTime } from '../utils/dates'
import CandidateSummary, { type Candidate } from './CandidateSummary'

// Before sign-in the shop's zone is the default one; the card must not use it for a backup from another zone.
const shop = vi.hoisted(() => ({ timeZone: 'Asia/Damascus' }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { timeZone: shop.timeZone } }),
}))

// Made at 11:00 UTC: 15:00 on a Dubai clock (UTC+4, no daylight saving), 11:00 in London in November.
const BACKUP = '2026-11-27T11:00:00.123456Z'

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

function backup(timeZone: string | null): Candidate {
  return {
    candidate_id: 'c1' as Candidate['candidate_id'],
    kind: 'backup_restore',
    source_filename: 'safqa-backup.sqlite3',
    schema_version: 1,
    backup_created_at: BACKUP as Candidate['backup_created_at'],
    shop_name: 'Harbor Cafe',
    time_zone: timeZone,
    counts: {},
    anomalies: [],
    report_path: '',
    requires_owner_login: false,
    staff_changes: [],
  }
}

function madeOn(candidate: Candidate): string {
  const html = renderToStaticMarkup(
    <LanguageContext.Provider value={english}>
      <CandidateSummary candidate={candidate} />
    </LanguageContext.Provider>,
  )
  const found = /<bdi dir="ltr">([^<]*)<\/bdi>/.exec(html)
  if (found === null) throw new Error(`no backup time on the card:\n${html}`)
  return found[1]
}

beforeEach(() => {
  shop.timeZone = DEFAULT_TIME_ZONE
})

test('the card shows the backup\'s time on the backup\'s own clock, not the default zone\'s', () => {
  expect(madeOn(backup('Asia/Dubai'))).toBe('27/11/2026 15:00')
  expect(madeOn(backup('Asia/Dubai'))).not.toBe(formatDateTime(BACKUP, DEFAULT_TIME_ZONE))
})

test('a backup with no zone keeps the shop\'s zone, as the card always did', () => {
  expect(madeOn(backup(null))).toBe(formatDateTime(BACKUP, DEFAULT_TIME_ZONE))

  shop.timeZone = 'Europe/London'
  expect(madeOn(backup(null))).toBe('27/11/2026 11:00')
})

test('a zone this device cannot format shows the shop\'s zone instead of crashing', () => {
  shop.timeZone = 'Europe/London'

  expect(madeOn(backup('Mars/Base'))).toBe('27/11/2026 11:00')
})
