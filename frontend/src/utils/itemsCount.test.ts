import { expect, test } from 'vitest'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { itemsCount } from './itemsCount'

test('Arabic counts items with the word form the number takes', () => {
  const count = (n: number) => itemsCount(n, 'ar', ar.historyPage.itemsCount)
  expect([0, 1, 2, 3, 10, 11, 99, 100, 103].map(count)).toEqual([
    'لا أصناف',
    'صنف واحد',
    'صنفان',
    '3 أصناف',
    '10 أصناف',
    '11 صنفاً',
    '99 صنفاً',
    '100 صنف',
    '103 أصناف',
  ])
})

test('English counts one item apart from the rest', () => {
  expect([0, 1, 2].map(n => itemsCount(n, 'en', en.historyPage.itemsCount))).toEqual(['0 items', '1 item', '2 items'])
})
