import { expect, test } from 'vitest'
import { choiceForKey, choiceFromDraft, stepPayChoice, type PayChoiceContext } from './payChoice.ts'

const baseCtx: PayChoiceContext = {
  totalCents: 2500,
  form: { received: '', partReceived: '', amount: '', partMethod: 'cash' },
  canSubmit: true,
  hasUnavailable: false,
  drawerKnownOpen: true,
}

test('choosing card by click or key 2 selects card without saving', () => {
  const byClick = stepPayChoice(null, { type: 'select', choice: 'card' }, baseCtx)
  expect(byClick).toEqual({
    payChoice: 'card',
    draftPatch: { checkoutStatus: 'paid', method: 'card' },
    paymentToSave: null,
  })

  const keyChoice = choiceForKey({ code: 'Digit2', key: '٢' })
  expect(keyChoice).toBe('card')
  expect(choiceForKey({ code: 'Numpad2', key: '2' })).toBe('card')
  expect(choiceForKey({ code: '', key: '2' })).toBe('card')

  const byKey = stepPayChoice('cash', { type: 'select', choice: keyChoice! }, baseCtx)
  expect(byKey.payChoice).toBe('card')
  expect(byKey.paymentToSave).toBeNull()
})

test('confirming Save in card mode saves once with method card and full total, even with drawer closed', () => {
  const saved = stepPayChoice('card', { type: 'confirm' }, { ...baseCtx, drawerKnownOpen: false })
  expect(saved).toEqual({
    payChoice: 'card',
    draftPatch: null,
    paymentToSave: { method: 'card', amount_paid: '25.00' },
  })
})

test('switching between cash, card, later and part before Save saves nothing', () => {
  let choice = null
  const saved: unknown[] = []
  for (const next of ['card', 'cash', 'later', 'part', 'card'] as const) {
    const step = stepPayChoice(choice, { type: 'select', choice: next }, baseCtx)
    choice = step.payChoice
    if (step.paymentToSave !== null) saved.push(step.paymentToSave)
  }
  expect(choice).toBe('card')
  expect(saved).toEqual([])
})

test('confirming refuses to save when blocked, unavailable, unchosen, or missing drawer/cash', () => {
  expect(stepPayChoice(null, { type: 'confirm' }, baseCtx).paymentToSave).toBeNull()
  expect(stepPayChoice('card', { type: 'confirm' }, { ...baseCtx, canSubmit: false }).paymentToSave).toBeNull()
  expect(stepPayChoice('card', { type: 'confirm' }, { ...baseCtx, hasUnavailable: true }).paymentToSave).toBeNull()
  expect(stepPayChoice('cash', {
    type: 'confirm',
  }, {
    ...baseCtx,
    drawerKnownOpen: false,
    form: { ...baseCtx.form, received: '25.00' },
  }).paymentToSave).toBeNull()
})

test('choiceFromDraft restores card and other saved choices', () => {
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'card', received: '' })).toBe('card')
  expect(choiceFromDraft({ checkoutStatus: 'debt', method: 'cash', received: '' })).toBe('later')
  expect(choiceFromDraft({ checkoutStatus: 'partial', method: 'card', received: '' })).toBe('part')
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'cash', received: '30' })).toBe('cash')
  expect(choiceFromDraft({ checkoutStatus: 'paid', method: 'cash', received: '' })).toBeNull()
})
