import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { parseCommandOutput } from '../api/contracts'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import DebtEditor, { type DebtEditAction } from './DebtEditor'

// The editor is driven the way the owner does it: search for another account, pick it, press Save.
// There is no browser here, so React's state hooks are replaced by ones that keep their values
// between two server renders (see test/liveRender.ts). The picker has state of its own, so it is
// stubbed; the stub keeps what the editor gave it so the test can search and pick through it.
const shown = vi.hoisted(() => ({
  picker: null as null | {
    query: string
    selected: number | undefined
    onSearch: (query: string) => void
    onSelect: (account: unknown) => void
  },
  body: null as unknown,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('./CustomerPicker', () => ({
  default: (props: NonNullable<typeof shown.picker>) => {
    shown.picker = props
    return <p>{props.selected === undefined ? 'nobody chosen' : `chosen ${props.selected}`}</p>
  },
}))
vi.mock('./ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./ui')>()),
  Modal: ({ children }: { children: ReactNode }) => { shown.body = children; return children },
}))

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}

// Two accounts share the name Hala. The debt is on the first one (id 1).
const accounts = parseCommandOutput('customers_list', [
  { id: 1, name: 'Hala', phone: '0911', note: null, credit_limit: null, balance: '450.00' },
  { id: 2, name: 'Hala', phone: '0922', note: null, credit_limit: null, balance: '30.00' },
])
const ledger = parseCommandOutput('customer_ledger', {
  customer_id: 1,
  customer_name: 'Hala',
  entries: [{
    kind: 'debt', id: 4, amount: '450.00', occurred_at: '2026-11-22T10:15:00.000000Z', remaining_balance: '450.00',
    status: 'open', sale_id: null, order_number: null, notes: '', items: [],
  }],
  debt_count: 1, payment_count: 0, return_count: 0,
  total_debts: '450.00', total_paid: '0.00', total_returned: '0.00', total_remaining: '450.00',
})
const [entry] = ledger.entries
if (entry.kind !== 'debt') throw new Error('The sample entry is a debt.')

let html = ''
function open(action: DebtEditAction) {
  const onSubmit = vi.fn()
  const draw = () => {
    live.begin()
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={english}>
        <DebtEditor action={action} customers={accounts} canWrite busy={false} checking={false} error={null}
          onSubmit={onSubmit} onClose={() => {}} />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
  return onSubmit
}

beforeEach(() => {
  live.reset()
  shown.picker = null
  shown.body = null
  html = ''
})

const form = () => findElement(shown.body, (element) => element.type === 'form')!
const save = () => (form().props!.onSubmit as (event: { preventDefault: () => void }) => void)({ preventDefault: () => {} })
const saveButton = () => findElement(shown.body, (element) => element.props?.type === 'submit')!
const edit: DebtEditAction = { kind: 'edit', customer: 'Hala', customerId: 1, entry }

test('editing a debt starts on the debt\'s own account, with its name in the search box', () => {
  open(edit)

  expect(shown.picker).toMatchObject({ query: 'Hala', selected: 1 })
  expect(html).toContain('chosen 1')
})

test('picking the other account and saving sends that account, so the debt moves', () => {
  const onSubmit = open(edit)

  shown.picker!.onSearch('0922')
  expect(shown.picker!.selected).toBeUndefined()
  shown.picker!.onSelect(accounts[1])
  expect(shown.picker).toMatchObject({ query: 'Hala', selected: 2 })
  save()

  expect(onSubmit).toHaveBeenCalledTimes(1)
  expect(onSubmit).toHaveBeenCalledWith({ customer_id: 2 })
})

test('saving without changing the account sends no account', () => {
  const onSubmit = open(edit)

  save()

  expect(onSubmit).toHaveBeenCalledWith({})
})

test('picking the debt\'s own account again is not a move', () => {
  const onSubmit = open(edit)

  shown.picker!.onSearch('Hal')
  shown.picker!.onSelect(accounts[0])
  save()

  expect(onSubmit).toHaveBeenCalledWith({})
})

test('while the search box has no chosen account, Save is off and nothing is sent', () => {
  const onSubmit = open(edit)

  shown.picker!.onSearch('Ha')
  expect(saveButton().props!.disabled).toBe(true)
  save()

  expect(onSubmit).not.toHaveBeenCalled()
})

test('a move and an edit to the amount go in one save', () => {
  const onSubmit = open(edit)

  shown.picker!.onSelect(accounts[1])
  const amount = findElement(shown.body, (element) => element.props?.['aria-label'] === en.forms.amount)!
  ;(amount.props!.onChange as (event: { target: { value: string } }) => void)({ target: { value: '500.00' } })
  save()

  expect(onSubmit).toHaveBeenCalledWith({ customer_id: 2, original_amount: '500.00' })
})

test('adding a debt still sends the chosen account, even the one the panel started on', () => {
  const onSubmit = open({ kind: 'add', customer: 'Hala', customerId: 1 })
  expect(shown.picker).toMatchObject({ selected: 1 })

  const amount = findElement(shown.body, (element) => element.props?.['aria-label'] === en.forms.amount)!
  ;(amount.props!.onChange as (event: { target: { value: string } }) => void)({ target: { value: '20.00' } })
  save()

  expect(onSubmit).toHaveBeenCalledWith({ customer_id: 1, original_amount: '20.00' })
})

// A debt added by hand takes a note when it is created, with the same box the edit form has.
const typeNote = (value: string) => {
  const box = findElement(shown.body, (element) => element.props?.['aria-label'] === en.debts.notes)!
  ;(box.props!.onChange as (event: { target: { value: string } }) => void)({ target: { value } })
}
const typeAmount = (value: string) => {
  const amount = findElement(shown.body, (element) => element.props?.['aria-label'] === en.forms.amount)!
  ;(amount.props!.onChange as (event: { target: { value: string } }) => void)({ target: { value } })
}

test('the add-debt form has the same notes box as the edit form', () => {
  for (const action of [{ kind: 'add', customer: 'Hala', customerId: 1 } as const, edit]) {
    open(action)

    expect(html).toContain(`aria-label="${en.debts.notes}"`)
    expect(html).toContain('<textarea')
  }
})

test('adding a debt with a note sends the note with it', () => {
  const onSubmit = open({ kind: 'add', customer: 'Hala', customerId: 1 })

  typeAmount('20.00')
  typeNote('  Pays on Friday  ')
  save()

  expect(onSubmit).toHaveBeenCalledWith({ customer_id: 1, original_amount: '20.00', notes: 'Pays on Friday' })
})

test('adding a debt with no note, or only spaces, sends no note', () => {
  const onSubmit = open({ kind: 'add', customer: 'Hala', customerId: 1 })

  typeAmount('20.00')
  typeNote('   ')
  save()

  expect(onSubmit).toHaveBeenCalledTimes(1)
  expect(onSubmit.mock.calls[0][0]).toEqual({ customer_id: 1, original_amount: '20.00' })
  expect(onSubmit.mock.calls[0][0]).not.toHaveProperty('notes')
})
