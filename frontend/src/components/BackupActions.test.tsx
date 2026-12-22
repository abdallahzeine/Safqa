// Choosing the second folder, from the reminder and from Settings.
import { beforeEach, expect, test, vi } from 'vitest'
import { clearSession, setSession } from '../api/client'
import type { BackupStatus } from '../api/contracts'
import { en } from '../i18n/en'
import { fake } from '../test/fakeInvoke'
import { draw, unmount } from '../test/hookHarness'
import { findElement } from '../test/liveRender'
import BackupPanel from './BackupPanel'
import BackupReminder from './BackupReminder'

const app = vi.hoisted(() => ({
  status: null as unknown,
  notify: vi.fn(),
  showError: vi.fn(),
  clearError: vi.fn(),
  folderChanged: vi.fn(),
  remindLater: vi.fn(),
  reloadLocation: vi.fn(async () => {}),
}))

vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  ...(await import('../test/hookHarness')).hooks,
}))
vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))
vi.mock('../i18n/useLanguage', async () => {
  const { en: texts } = await import('../i18n/en')
  return { useLanguage: () => ({ t: texts }) }
})
vi.mock('../i18n/useFormat', async () => {
  const { errorMessage } = await import('../api/client')
  const { en: texts } = await import('../i18n/en')
  return { useFormat: () => ({ formatError: (err: unknown) => errorMessage(err, texts) }) }
})
vi.mock('./useBanner', () => ({ useBanner: () => ({ showError: app.showError, clearError: app.clearError }) }))
vi.mock('./useToast', () => ({ useToast: () => ({ notify: app.notify }) }))
vi.mock('./useBackupStatus', () => ({
  useBackupStatus: () => ({
    status: app.status, dismissed: false, folderChanged: app.folderChanged, remindLater: app.remindLater,
  }),
}))
vi.mock('../auth/AuthContext', () => ({ useAuth: () => ({ refreshStatus: async () => {} }) }))
vi.mock('../hooks', () => ({
  useLoad: () => ({ data: 'E:\\copies', loading: false, error: null, reload: app.reloadLocation }),
}))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'
const onPc: BackupStatus = {
  last_copy_at: '2026-12-22T07:38:00.000000Z' as BackupStatus['last_copy_at'], second_folder: false, second_copy_at: null,
}
const sent = (clear: boolean) => ({ request: { session_id: sessionId, input: { clear } } })

async function press(component: () => unknown, label: string) {
  const button = findElement(draw(component), (element) => element.props?.children === label)
  expect(button, label).not.toBeNull()
  ;(button!.props!.onClick as () => void)()
  await new Promise((resolve) => setTimeout(resolve, 0))
}

beforeEach(() => {
  unmount()
  fake.reset()
  clearSession()
  setSession(sessionId)
  vi.clearAllMocks()
  app.status = onPc
})

test('the reminder opens the folder dialog, then says the folder is chosen and reads the status again', async () => {
  fake.reply('backup_location_set', 'E:\\copies')
  await press(BackupReminder, en.backup.chooseLocation)
  expect(fake.calls('backup_location_set')).toEqual([sent(false)])
  expect(app.notify).toHaveBeenCalledWith('Folder chosen. Copies will be kept there too.')
  expect(app.folderChanged).toHaveBeenCalledOnce()
})

test('closing the folder dialog changes nothing', async () => {
  fake.reply('backup_location_set', null)
  await press(BackupReminder, en.backup.chooseLocation)
  expect(app.notify).not.toHaveBeenCalled()
  expect(app.folderChanged).not.toHaveBeenCalled()
  expect(app.showError).not.toHaveBeenCalled()
})

test('a refused folder shows the ordinary error banner', async () => {
  fake.fail('backup_location_set', { code: 'invalid_backup', message: 'Not there.' })
  await press(BackupReminder, en.backup.chooseLocation)
  expect(app.showError).toHaveBeenCalledWith(en.errors.invalid_backup)
  expect(app.notify).not.toHaveBeenCalled()
  expect(app.folderChanged).not.toHaveBeenCalled()
})

test('"remind me later" hides the reminder', async () => {
  await press(BackupReminder, en.backup.remindLater)
  expect(app.remindLater).toHaveBeenCalledOnce()
  expect(fake.calls('backup_location_set')).toEqual([])
})

test('choosing or removing the folder in Settings reads the status again', async () => {
  fake.reply('backup_location_set', 'F:\\other')
  await press(BackupPanel, en.backup.chooseLocation)
  expect(app.folderChanged).toHaveBeenCalledTimes(1)

  fake.reply('backup_location_set', null)
  await press(BackupPanel, en.backup.clearLocation)
  expect(app.folderChanged).toHaveBeenCalledTimes(2)
  expect(fake.calls('backup_location_set')).toEqual([sent(false), sent(true)])

  await press(BackupPanel, en.backup.chooseLocation)
  expect(app.folderChanged).toHaveBeenCalledTimes(2)
})

test('Settings reads the folder again when the reminder above it chose one', () => {
  draw(BackupPanel)
  draw(BackupPanel)
  expect(app.reloadLocation).not.toHaveBeenCalled()
  app.status = { ...onPc, second_folder: true }
  draw(BackupPanel)
  draw(BackupPanel)
  expect(app.reloadLocation).toHaveBeenCalledOnce()
})
