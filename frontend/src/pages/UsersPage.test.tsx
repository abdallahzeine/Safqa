import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { apiErrorSchema, parseCommandOutput } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import UsersPage from './UsersPage'

// The owner changes a user's role the way they do in the app: press "Make owner" or "Make cashier" in
// the user's row, then confirm in the dialog. There is no browser here, so React's state hooks are
// replaced by ones that keep their values between two server renders (see test/liveRender.ts), and the
// parts with state of their own are stubbed. The stubs keep what the page gave them (the user table, the
// dialog) so the test can press its buttons.
const shown = vi.hoisted(() => ({
  users: [] as unknown[],
  lists: [] as unknown[],
  // The content of each panel: the add-user form is in the first one.
  panels: [] as unknown[],
  modal: null as null | { title: unknown; children?: unknown; actions?: unknown },
  banner: null as string | null,
  updateUser: undefined as unknown as (id: number, changes: unknown) => Promise<unknown>,
  createUser: undefined as unknown as (input: unknown) => Promise<unknown>,
  reloadUsers: undefined as unknown as () => Promise<void>,
  reloadAudit: undefined as unknown as () => Promise<void>,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: true, user: { id: 1 }, logout: async () => {} }),
}))
vi.mock('../components/useBanner', () => ({
  useBanner: () => ({
    showError: (message: string) => { shown.banner = message },
    showWarning: () => {},
    clearError: () => { shown.banner = null },
  }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({ useShopSettings: () => ({ settings: { timeZone: 'UTC' } }) }))
vi.mock('../hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../hooks')>()),
  useDebounced: <T,>(value: T) => value,
  useLoad: () => ({ data: shown.users, loading: false, error: null, reload: () => shown.reloadUsers() }),
  usePagedLoad: () => ({
    rows: [], nextOffset: null, loading: false, loadingMore: false, error: null,
    loadMore: async () => {}, reload: () => shown.reloadAudit(),
  }),
}))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  // The page has two of these: the user table first, then the activity log.
  Async: ({ children }: { children: ReactNode }) => { shown.lists.push(children); return children },
  Panel: ({ title, children }: { title: ReactNode; children: ReactNode }) => {
    shown.panels.push(children)
    return <section><h2>{title}</h2>{children}</section>
  },
  Modal: (props: NonNullable<typeof shown.modal> & { title: ReactNode; children?: ReactNode; actions?: ReactNode }) => {
    shown.modal = props
    return <dialog><h3>{props.title}</h3>{props.children}{props.actions}</dialog>
  },
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return {
    ...original,
    api: {
      ...original.api,
      updatePosUser: (id: number, changes: unknown) => shown.updateUser(id, changes),
      createPosUser: (input: unknown) => shown.createUser(input),
    },
  }
})

const ME = 1
const CASHIER = 2
const OTHER_OWNER = 3
const MAIN_OWNER = 4

function person(id: number, username: string, role: 'admin' | 'user') {
  return { id, username, role, is_active: true, must_change_password: false, is_admin: role === 'admin' }
}

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

let html = ''
function show(language: LanguageContextValue) {
  const draw = () => {
    live.begin()
    shown.lists = []
    shown.panels = []
    shown.modal = null
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <UsersPage />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
}

beforeEach(() => {
  live.reset()
  shown.lists = []
  shown.panels = []
  shown.modal = null
  shown.banner = null
  shown.updateUser = vi.fn(async () => ({}))
  shown.createUser = vi.fn(async () => ({}))
  shown.reloadUsers = vi.fn(async () => {})
  shown.reloadAudit = vi.fn(async () => {})
  shown.users = parseCommandOutput('users_list', [
    person(ME, 'Sara', 'admin'),
    person(CASHIER, 'Omar', 'user'),
    person(OTHER_OWNER, 'Lina', 'admin'),
    person(MAIN_OWNER, 'Founder', 'admin'),
  ])
  html = ''
})

// The row of one user in the table, and a button in it.
function rowOf(username: string) {
  const row = findElement(shown.lists[0], (element) =>
    element.type === 'tr' && findElement(element, (cell) => cell.type === 'td' && cell.props?.children === username) !== null)
  expect(row).not.toBeNull()
  return row
}
const rowButton = (username: string, label: string) =>
  findElement(rowOf(username), (element) => element.type === 'button' && element.props?.children === label)
const press = (button: ReturnType<typeof findElement>) => {
  expect(button).not.toBeNull()
  ;(button!.props!.onClick as () => void)()
}
// A button in the open dialog (the confirm step).
const dialogButton = (label: string) =>
  findElement(shown.modal?.actions, (element) => typeof element.props?.onClick === 'function' && element.props.children === label)

const updateCalls = () => vi.mocked(shown.updateUser).mock.calls

function refuse(code: 'last_admin' | 'not_found' | 'validation', fields?: Record<string, string[]>) {
  shown.updateUser = vi.fn(async () => {
    throw new DesktopInvokeError({
      kind: 'backend',
      error: apiErrorSchema.parse({ code, message: 'Refused.', ...(fields ? { fields } : {}) }),
    })
  })
}

test('a cashier row offers Make owner, and confirming sends the new role and reloads the list', async () => {
  show(english)
  press(rowButton('Omar', 'Make owner'))

  // The confirm step names the user and the new role, and nothing is sent yet.
  expect(html).toContain(en.usersPage.makeOwnerConfirm.replace('{name}', 'Omar'))
  expect(updateCalls()).toHaveLength(0)

  press(dialogButton('Make owner'))

  expect(updateCalls()).toEqual([[CASHIER, { role: 'admin' }]])
  await vi.waitFor(() => expect(shown.reloadUsers).toHaveBeenCalled())
  expect(shown.reloadAudit).toHaveBeenCalled()
  expect(html).not.toContain('<dialog')
  expect(shown.banner).toBeNull()
})

test('an owner row offers Make cashier, and confirming sends the cashier role', async () => {
  show(english)
  expect(rowButton('Lina', 'Make owner')).toBeNull()
  press(rowButton('Lina', 'Make cashier'))

  expect(html).toContain(en.usersPage.makeCashierConfirm.replace('{name}', 'Lina'))

  press(dialogButton('Make cashier'))

  expect(updateCalls()).toEqual([[OTHER_OWNER, { role: 'user' }]])
  await vi.waitFor(() => expect(shown.reloadUsers).toHaveBeenCalled())
})

test('cancelling the confirm sends nothing and closes it', () => {
  show(english)
  press(rowButton('Omar', 'Make owner'))
  expect(html).toContain('<dialog')

  press(dialogButton(en.common.cancel))

  expect(updateCalls()).toHaveLength(0)
  expect(shown.reloadUsers).not.toHaveBeenCalled()
  expect(html).not.toContain('<dialog')
})

test('your own row has no role action, so you cannot take away your own owner pages', () => {
  show(english)

  expect(rowButton('Sara', 'Make owner')).toBeNull()
  expect(rowButton('Sara', 'Make cashier')).toBeNull()
  // The other actions are still there.
  expect(rowButton('Sara', en.usersPage.turnOff)).not.toBeNull()
})

test('the last active owner cannot be made a cashier: the refusal shows its message and the list is not reloaded', async () => {
  refuse('last_admin')
  show(english)
  press(rowButton('Lina', 'Make cashier'))
  press(dialogButton('Make cashier'))

  await vi.waitFor(() => expect(shown.banner).toBe(en.errors.last_admin))
  expect(shown.reloadUsers).not.toHaveBeenCalled()
})

test("the shop's main owner cannot be made a cashier: the refusal says so in plain words", async () => {
  refuse('validation', { role: ['A superuser retains owner permission.'] })
  show(english)
  press(rowButton('Founder', 'Make cashier'))
  press(dialogButton('Make cashier'))

  await vi.waitFor(() => expect(shown.banner).toBe(en.usersPage.superuserKeepsOwner))
  expect(shown.banner).not.toBe(en.errors.validation)
})

test('any other refusal shows the usual message for it', async () => {
  refuse('not_found')
  show(english)
  press(rowButton('Omar', 'Make owner'))
  press(dialogButton('Make owner'))

  await vi.waitFor(() => expect(shown.banner).toBe(en.errors.not_found))
})

// The add-user form: type a name and a password the way the owner does, then press Add user.
type Field = ReturnType<typeof findElement>
const formInput = (label: string): Field =>
  findElement(shown.panels[0], (element) => element.type === 'input' && element.props?.['aria-label'] === label)
const typeInto = (field: Field, value: string) => {
  expect(field).not.toBeNull()
  ;(field!.props!.onChange as (event: unknown) => void)({ target: { value } })
}
const submitAddUser = () => {
  const form = findElement(shown.panels[0], (element) => element.type === 'form')
  expect(form).not.toBeNull()
  ;(form!.props!.onSubmit as (event: unknown) => void)({ preventDefault: () => {} })
}
const showsError = (field: Field) => String(field?.props?.className).includes('input-error')

function refuseAdd(code: 'validation' | 'username_taken', fields?: Record<string, string[]>) {
  shown.createUser = vi.fn(async () => {
    throw new DesktopInvokeError({
      kind: 'backend',
      error: apiErrorSchema.parse({ code, message: 'Refused.', ...(fields ? { fields } : {}) }),
    })
  })
}

function addUser(username: string, password: string) {
  show(english)
  typeInto(formInput(en.usersPage.username), username)
  typeInto(formInput(en.usersPage.password), password)
  submitAddUser()
}

test('a username Rust refuses is flagged at the username box, not the password box', async () => {
  refuseAdd('validation', { username: ['Use 1 to 150 letters, numbers or @ . + - _.'] })
  addUser('ali ahmed', 'a-good-password')

  await vi.waitFor(() => expect(html).toContain('id="new-user-error"'))
  expect(showsError(formInput(en.usersPage.username))).toBe(true)
  expect(formInput(en.usersPage.username)?.props?.['aria-describedby']).toBe('new-user-error')
  expect(showsError(formInput(en.usersPage.password))).toBe(false)
  expect(formInput(en.usersPage.password)?.props?.['aria-describedby']).toBeUndefined()
  expect(html).toContain('Use letters, numbers, spaces and @ . + - _ only, up to 150 characters.')
  expect(html).not.toContain(en.errors.validation)
})

test('the password rule shows before any mistake, and a mistake takes its place', () => {
  const rule = 'The password needs at least 8 characters.'
  show(english)
  expect(html).toContain(rule)
  expect(formInput(en.usersPage.password)?.props?.['aria-describedby']).toBe('new-password-rule')

  typeInto(formInput(en.usersPage.username), 'ali')
  typeInto(formInput(en.usersPage.password), 'short')
  submitAddUser()

  expect(html).toContain(en.auth.passwordTooShort)
  expect(html).not.toContain(rule)
})

test('the reset dialog says the password rule under its box', () => {
  show(english)
  const before = html.split('The password needs at least 8 characters.').length
  press(rowButton('Omar', en.usersPage.resetPassword))

  expect(html.split('The password needs at least 8 characters.')).toHaveLength(before + 1)
})

test('a password Rust refuses is still flagged at the password box', async () => {
  refuseAdd('validation', { password: ['Password must contain at least eight characters.'] })
  addUser('ali', 'a-good-password')

  await vi.waitFor(() => expect(html).toContain('id="new-user-error"'))
  expect(showsError(formInput(en.usersPage.password))).toBe(true)
  expect(showsError(formInput(en.usersPage.username))).toBe(false)
})

test('a refusal that names a field the form does not show keeps its place at the password box', async () => {
  refuseAdd('validation', { shop_name: ['Shop name must contain 1 to 255 characters.'] })
  addUser('ali', 'a-good-password')

  await vi.waitFor(() => expect(html).toContain('id="new-user-error"'))
  expect(showsError(formInput(en.usersPage.password))).toBe(true)
  expect(showsError(formInput(en.usersPage.username))).toBe(false)
})

test('a name that is already taken is flagged at the username box', async () => {
  refuseAdd('username_taken')
  addUser('Omar', 'a-good-password')

  await vi.waitFor(() => expect(html).toContain('id="new-user-error"'))
  expect(showsError(formInput(en.usersPage.username))).toBe(true)
  expect(showsError(formInput(en.usersPage.password))).toBe(false)
  expect(html).toContain(en.errors.username_taken)
})

test('the actions, the confirm step and the refusals read in Arabic too', async () => {
  show(arabic)
  expect(rowButton('Omar', 'جعله مالكًا')).not.toBeNull()
  press(rowButton('Lina', 'جعله أمين صندوق'))

  expect(html).toContain('هل تريد جعل Lina أمين صندوق؟')

  refuse('validation', { role: ['A superuser retains owner permission.'] })
  press(dialogButton('جعله أمين صندوق'))

  await vi.waitFor(() => expect(shown.banner).toBe('هذا الحساب هو المالك الرئيسي للمتجر ولا يمكن تحويله إلى أمين صندوق.'))
})
