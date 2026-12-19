import { expect, test } from 'vitest'
import { apiErrorSchema } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { printFailureView } from './printFailure'

function backend(code: string): DesktopInvokeError {
  return new DesktopInvokeError({ kind: 'backend', error: apiErrorSchema.parse({ code, message: 'x' }) })
}

const newCodes = ['printer_offline', 'printer_paper_out', 'printer_timeout'] as const

test.each(newCodes)('%s shows its own text and the retry button, in both languages', (code) => {
  for (const t of [en, ar]) {
    const view = printFailureView(backend(code), 'report', t)
    expect(view).toEqual({ text: t.errors[code], canRetry: true, missing: false })
  }
})

test.each(newCodes)('%s on a receipt adds the sale-saved note', (code) => {
  for (const t of [en, ar]) {
    const view = printFailureView(backend(code), 'receipt', t)
    expect(view.text).toBe(`${t.errors[code]} ${t.printing.saleSaved}`)
    expect(view.canRetry).toBe(true)
  }
})

test('a failed payment receipt print says the payment was saved, in both languages', () => {
  for (const t of [en, ar]) {
    const view = printFailureView(backend('printer_paper_out'), 'payment_receipt', t)
    expect(view.text).toBe(`${t.errors.printer_paper_out} ${t.printing.paymentSaved}`)
    expect(view.canRetry).toBe(true)
  }
})

test('printer_missing keeps its own text, the retry button and the Settings link', () => {
  for (const t of [en, ar]) {
    expect(printFailureView(backend('printer_missing'), 'report', t)).toEqual({
      text: t.printing.printerMissing,
      canRetry: true,
      missing: true,
    })
    expect(printFailureView(backend('printer_missing'), 'receipt', t).text).toBe(
      `${t.printing.printerMissing} ${t.printing.saleSaved}`,
    )
  }
})

test('print_failed keeps its own text and the retry button', () => {
  for (const t of [en, ar]) {
    expect(printFailureView(backend('print_failed'), 'closeout', t)).toEqual({
      text: t.printing.printFailed,
      canRetry: true,
      missing: false,
    })
    expect(printFailureView(backend('print_failed'), 'receipt', t).text).toBe(
      `${t.printing.printFailed} ${t.printing.saleSaved}`,
    )
  }
})

test.each(['print_unsupported', 'forbidden', 'session_locked'])(
  '%s shows the error text with no retry button and no sale-saved note',
  (code) => {
    for (const t of [en, ar]) {
      const view = printFailureView(backend(code), 'receipt', t)
      expect(view).toEqual({ text: t.errors[code as keyof typeof t.errors], canRetry: false, missing: false })
    }
  },
)

test('an error that is not from the desktop shows the internal text with no retry button', () => {
  expect(printFailureView(new Error('boom'), 'receipt', en)).toEqual({
    text: en.errors.internal,
    canRetry: false,
    missing: false,
  })
})
