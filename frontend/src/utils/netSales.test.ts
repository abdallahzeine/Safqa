import { expect, test } from 'vitest'
import { netSalesParts } from './netSales'

const report = (total: string, returned: string, cancelled = '0.00') => ({
  summary: { total_sales: total },
  returns: { total: returned },
  cancelled: { total: cancelled },
})

test('net sales is total sales less what was returned or cancelled from them', () => {
  expect(netSalesParts(report('500.00', '120.00'))).toEqual([
    { key: 'sales', cents: 50000 },
    { key: 'returns', cents: 12000 },
  ])
})

test('sales made and cancelled inside the period are not in total sales, so they are not taken off again', () => {
  expect(netSalesParts(report('500.00', '120.00', '80.00'))).toEqual([
    { key: 'sales', cents: 50000 },
    { key: 'returns', cents: 12000 },
  ])
  expect(netSalesParts(report('500.00', '0.00', '80.00'))).toEqual([])
})

test('a part that is zero is left out, and with nothing taken off there is no sum to show', () => {
  // A return today of last week's sale, on a day with no sales.
  expect(netSalesParts(report('0.00', '100.00'))).toEqual([{ key: 'returns', cents: 10000 }])
  expect(netSalesParts(report('500.00', '0.00'))).toEqual([])
  expect(netSalesParts(report('0.00', '0.00'))).toEqual([])
})
