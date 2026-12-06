import { expect, test } from 'vitest'
import { refundAmounts } from './returnAmounts'

test('reduces the debt first and limits the choice to the cash and card still refundable', () => {
  expect(refundAmounts(3500, 1000, { cash: 2000, card: 1500, other: 0 })).toEqual({
    debt: 1000, refund: 2500, minCash: 1000, maxCash: 2000, other: 0,
  })
})
