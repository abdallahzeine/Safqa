import { useState } from 'react'
import { variantLabel, type Sale } from '../api/client'
import type { CommandInput } from '../api/contracts'
import { useFormat } from '../i18n/useFormat'
import { useLanguage } from '../i18n/useLanguage'
import { parseWholeNumber } from '../utils/digits'
import { returnMissing } from '../utils/missingInput'
import { formatBox, formatWire, lineTotal, parseMoney, sumCents, wireToCents } from '../utils/money'
import { availableRefunds, refundAmounts, remainingItems } from '../utils/returnAmounts'
import { Button, Field, Modal, Row } from './ui'

type ReturnLine = CommandInput<'sale_return'>['lines'][number]
type RefundInput = Pick<CommandInput<'sale_cancel'>, 'reason' | 'refund_cash'>

export function SaleReturnDialog({ sale, cancel, busy, error, onClose, onSubmit }: {
  sale: Sale
  cancel: boolean
  busy: boolean
  error: string | null
  onClose: () => void
  onSubmit: (input: RefundInput, lines: ReturnLine[]) => void
}) {
  const { t } = useLanguage()
  const { moneyCents } = useFormat()
  const [quantities, setQuantities] = useState<Record<number, number>>({})
  const [quantityTexts, setQuantityTexts] = useState<Record<number, string>>({})
  const [reason, setReason] = useState('')
  const [cashInput, setCashInput] = useState<string | null>(null)
  const items = remainingItems(sale).filter(item => item.available > 0)
  const selected = items.map(item => ({
    item,
    quantity: cancel ? item.available : quantities[item.id] ?? 0,
  })).filter(line => line.quantity > 0)
  const total = sumCents(selected.map(({ item, quantity }) => lineTotal(item.unit_price, quantity)))
  const limits = availableRefunds(sale)
  const { debt, refund, other, minCash, maxCash } = refundAmounts(total, wireToCents(sale.remaining), limits)
  const cash = cashInput === null || minCash === maxCash ? maxCash : parseMoney(cashInput)
  const validAllocation = cash !== null && cash >= minCash && cash <= maxCash && other <= limits.other
  const card = validAllocation ? refund - other - cash : 0
  const cleanReason = reason.trim()
  const missing = returnMissing({ cancel, selectedCount: selected.length, reason, cashOk: validAllocation })
  const missingText = {
    items: t.returns.missingItems,
    cash: t.returns.missingCash,
    reason: cancel ? t.returns.missingCancelReason : t.returns.missingReason,
  }

  return (
    <Modal
      title={
        <span>
          {cancel ? t.actions.cancelSale : t.returns.action} <bdi dir="ltr">#{sale.order_number}</bdi>
        </span>
      }
      onClose={onClose}
      className="max-w-lg"
      actions={<>
        <Button className="btn-sm" disabled={busy} onClick={onClose}>{t.common.close}</Button>
        <Button
          className={cancel ? 'btn-error btn-sm' : 'btn-primary btn-sm'}
          loading={busy}
          disabled={missing !== null}
          onClick={() => {
            if (cash === null) return
            onSubmit(
              { reason: cleanReason, refund_cash: formatWire(cash) },
              selected.map(({ item, quantity }) => ({ item_id: item.id, quantity })),
            )
          }}
        >{t.common.confirm}</Button>
      </>}
    >
      {cancel ? (
        <p className="mt-3 text-sm">{t.historyPage.cancelStays}</p>
      ) : (
        <div className="mt-3">
          {items.map(item => (
            <Field key={item.id} label={variantLabel(item.product_name, item.variant_name)}
              hint={`${t.returns.remaining}: ${item.available}`}>
              <input
                className="input input-sm w-28"
                aria-label={`${t.returns.quantity} · ${variantLabel(item.product_name, item.variant_name)}`}
                type="text" inputMode="numeric" disabled={busy}
                value={quantityTexts[item.id] ?? String(quantities[item.id] ?? 0)}
                onChange={event => {
                  const raw = event.target.value
                  if (raw.trim() === '') {
                    setQuantityTexts(current => ({ ...current, [item.id]: raw }))
                    setQuantities(current => ({ ...current, [item.id]: 0 }))
                    setCashInput(null)
                    return
                  }
                  const quantity = parseWholeNumber(raw)
                  if (quantity === null || quantity > item.available) return
                  setQuantityTexts(current => ({ ...current, [item.id]: raw }))
                  setQuantities(current => ({ ...current, [item.id]: quantity }))
                  setCashInput(null)
                }}
              />
            </Field>
          ))}
        </div>
      )}
      <Field label={t.returns.reason}>
        <input className="input input-sm w-full" aria-label={t.returns.reason}
          maxLength={120} value={reason} onChange={event => setReason(event.target.value)} disabled={busy} required />
      </Field>
      {selected.length > 0 && (
        <div className="mt-3 space-y-2 text-sm">
          <Row label={t.returns.value}>{moneyCents(total)}</Row>
          <Row label={t.returns.debtReduced}>{moneyCents(debt)}</Row>
          {minCash < maxCash ? (
            <Field label={t.returns.cash} hint={`${moneyCents(minCash)} – ${moneyCents(maxCash)}`}>
              <input className="input input-sm w-32" aria-label={t.returns.cash}
                inputMode="decimal" value={cashInput ?? formatBox(maxCash)} disabled={busy}
                onChange={event => setCashInput(event.target.value)} />
            </Field>
          ) : (
            <Row label={t.returns.cash}>{moneyCents(maxCash)}</Row>
          )}
          <Row label={t.returns.card}>{validAllocation ? moneyCents(card) : '—'}</Row>
          {other > 0 && <Row label={t.returns.other}>{moneyCents(other)}</Row>}
          {card > 0 && <p className="text-xs opacity-70">{t.returns.cardTerminal}</p>}
        </div>
      )}
      {error && <div className="mt-3"><div role="alert" className="alert alert-error alert-soft">{error}</div></div>}
      <p className="mt-3 min-h-7 text-sm" aria-live="polite">
        {missing && <span className={missing === 'cash' ? 'text-error' : 'opacity-70'}>{missingText[missing]}</span>}
      </p>
    </Modal>
  )
}
