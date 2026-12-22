// What the owner sees about backups: the reminder above the page, the date in the side menu and the
// two dates beside the second folder in Settings.
import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { expect, test, vi } from 'vitest'
import type { BackupStatus } from '../api/contracts'
import { utcMicrosSchema } from '../api/contracts'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import type { PageId } from '../i18n/types'
import BackupPanel from './BackupPanel'
import Layout from './Layout'
import { BackupStatusContext, type BackupStatusValue } from './useBackupStatus'
import { BannerContext, type BannerValue } from './useBanner'
import { ToastContext } from './useToast'

vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ user: null, logout: async () => {}, refreshStatus: async () => {} }) }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { timeZone: 'Asia/Damascus' } }),
}))
vi.mock('./PendingBanner', () => ({ default: () => null }))
vi.mock('./DailyCopiesList', () => ({ default: () => null }))
vi.mock('../hooks', () => ({
  useLoad: () => ({ data: null, loading: false, error: null, reload: async () => {} }),
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl' }

const banner: BannerValue = {
  error: null, warning: null, showError: () => {}, showWarning: () => {},
  clearError: () => {}, clearWarning: () => {}, clear: () => {},
}

const onPc = utcMicrosSchema.parse('2026-12-22T07:38:00.000000Z')
const status = (changes: Partial<BackupStatus> = {}): BackupStatus => ({
  last_copy_at: onPc, second_folder: false, second_copy_at: null, ...changes,
})
// 07:38 UTC on the shop's clock in Damascus.
const onShopClock = '<bdi dir="ltr">22/12/2026 10:38</bdi>'

function render(children: ReactNode, value: Partial<BackupStatusValue>, language = english): string {
  const backup: BackupStatusValue = {
    status: null, dismissed: false, reload: () => {}, remindLater: () => {}, folderChanged: () => {}, ...value,
  }
  return renderToStaticMarkup(
    <LanguageContext.Provider value={language}>
      <BannerContext.Provider value={banner}>
        <ToastContext.Provider value={{ notify: () => {} }}>
          <BackupStatusContext.Provider value={backup}>{children}</BackupStatusContext.Provider>
        </ToastContext.Provider>
      </BannerContext.Provider>
    </LanguageContext.Provider>,
  )
}

const layout = (value: Partial<BackupStatusValue>, page: PageId = 'history', language = english) =>
  render(
    <Layout activePage={page} onNavigate={() => {}} shopName="Safqa" username="owner" role="admin">
      <p>page content</p>
    </Layout>,
    value,
    language,
  )

const aboveThePage = (html: string) => html.slice(html.indexOf('<main'), html.indexOf('page content'))
const sideMenu = (html: string) => html.slice(html.indexOf('<nav'), html.indexOf('</nav>'))
const plain = (html: string) => html.replaceAll('&#x27;', "'")

test('the reminder sits above every page, with a way to choose a folder or to be reminded later', () => {
  for (const [language, warning, choose, later] of [
    [english, "Copies of the shop's data are only on this PC. If its disk fails, everything is lost. Choose a folder on a USB stick or another disk.", 'Choose folder', 'Remind me later'],
    [arabic, 'نسخ بيانات المحل محفوظة على هذا الجهاز فقط. إذا تعطّل القرص ضاعت كل البيانات. اختر مجلداً على فلاشة USB أو قرص آخر.', 'اختر مجلداً', 'ذكّرني لاحقاً'],
  ] as const) {
    for (const page of ['sales', 'history'] as const) {
      const banners = plain(aboveThePage(layout({ status: status() }, page, language)))
      expect(banners).toContain('alert-warning alert-soft')
      expect(banners).toContain(warning)
      expect(banners).toMatch(new RegExp(`<button[^>]*btn-primary[^>]*>${choose}</button>`))
      expect(banners).toMatch(new RegExp(`<button[^>]*btn-ghost[^>]*>${later}</button>`))
    }
  }
})

test('on the selling page the reminder stays inside the scrolling banner area', () => {
  const html = aboveThePage(layout({ status: status() }, 'sales'))
  expect(html.indexOf('overflow-y-auto')).toBeGreaterThan(-1)
  expect(html.indexOf('overflow-y-auto')).toBeLessThan(html.indexOf('alert-warning'))
})

test('no reminder with a second folder, after "remind me later", or with nothing known', () => {
  for (const value of [
    { status: status({ second_folder: true }) },
    { status: status(), dismissed: true },
    { status: status({ last_copy_at: null }) },
    { status: null },
  ]) {
    expect(aboveThePage(layout(value)), JSON.stringify(value)).not.toContain('alert')
  }
})

test('the side menu ends with the date of the last copy on the shop clock', () => {
  const menu = sideMenu(layout({ status: status() }))
  expect(menu).toContain(en.backup.lastCopy)
  expect(menu).toContain(onShopClock)
  expect(menu.indexOf(en.backup.lastCopy)).toBeGreaterThan(menu.lastIndexOf('</ul>'))
})

test('with a second folder the side menu speaks about that folder, and says when it has no copy yet', () => {
  const menu = sideMenu(layout({ status: status({ second_folder: true }) }, 'history', arabic))
  expect(menu).toContain('آخر نسخة في المجلد الثاني')
  expect(menu).toContain('لم تُحفظ بعد')
  expect(menu).not.toContain('<bdi dir="ltr">')
})

test('the side menu says nothing about backups without an answer (a cashier, or a failed read)', () => {
  const menu = sideMenu(layout({ status: null }))
  expect(menu).not.toContain(en.backup.lastCopy)
  expect(menu).not.toContain(en.backup.neverCopied)
})

test('Settings shows the last copy on this PC and in the second folder', () => {
  const both = render(<BackupPanel />, { status: status({ second_folder: true }) })
  expect(both).toContain(en.backup.lastCopy)
  expect(both).toContain(onShopClock)
  expect(both).toContain(en.backup.lastSecondCopy)
  expect(both).toContain(en.backup.neverCopied)

  const pcOnly = render(<BackupPanel />, { status: status() })
  expect(pcOnly).toContain(en.backup.lastCopy)
  expect(pcOnly).not.toContain(en.backup.lastSecondCopy)

  const unknown = render(<BackupPanel />, { status: null })
  expect(unknown).not.toContain(en.backup.lastCopy)
})
