import type { SalesReport } from '../api/contracts.ts'
import { wireToCents } from './money.ts'

interface ReportLine {
  key: 'cash' | 'card' | 'other' | 'later' | 'collected'
  cents: number
}

export function reportLines({ split, collections }: SalesReport): ReportLine[] {
  const lines: ReportLine[] = [
    { key: 'cash', cents: wireToCents(split.cash) },
    { key: 'card', cents: wireToCents(split.card) },
  ]

  const other = wireToCents(split.other)
  if (other > 0) lines.push({ key: 'other', cents: other })

  lines.push(
    { key: 'later', cents: wireToCents(split.pay_later) },
    { key: 'collected', cents: wireToCents(collections.total) },
  )

  return lines
}
