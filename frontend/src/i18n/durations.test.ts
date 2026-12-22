import { expect, test } from 'vitest'
import { errorMessage } from '../api/client'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { apiErrorSchema } from '../api/contracts'
import { auditSentence } from '../utils/auditSentence'
import { ar } from './ar'
import { en } from './en'

test('Arabic words a number of seconds and minutes the way the number needs', () => {
  expect([0, 1, 2, 3, 10, 11, 100].map(ar.durations.seconds)).toEqual([
    '0 ثانية', 'ثانية واحدة', 'ثانيتين', '3 ثوانٍ', '10 ثوانٍ', '11 ثانية', '100 ثانية',
  ])
  expect([1, 2, 3, 15].map(ar.durations.minutes)).toEqual(['دقيقة واحدة', 'دقيقتين', '3 دقائق', '15 دقيقة'])
})

test('English counts one second and one minute apart from the rest', () => {
  expect([1, 2].map(en.durations.seconds)).toEqual(['1 second', '2 seconds'])
  expect([1, 2].map(en.durations.minutes)).toEqual(['1 minute', '2 minutes'])
})

test('the wait after too many wrong passwords uses those words', () => {
  const wait = (seconds: number) => new DesktopInvokeError({
    kind: 'backend',
    error: apiErrorSchema.parse({ code: 'too_many_attempts', message: 'Wait.', details: { retry_after_seconds: seconds } }),
  })

  expect(errorMessage(wait(3), ar)).toBe('كلمات مرور خاطئة كثيرة. حاول مرة أخرى بعد 3 ثوانٍ.')
  expect(errorMessage(wait(1), en)).toBe('Too many wrong passwords. Try again in 1 second.')
  expect(ar.auth.waitSeconds.replace('{seconds}', ar.durations.seconds(2))).toBe('رموز خاطئة كثيرة. حاول مرة أخرى بعد ثانيتين.')
  expect(en.auth.waitSeconds.replace('{seconds}', en.durations.seconds(30))).toBe('Too many wrong codes. Try again in 30 seconds.')
})

test('the activity log words the pause, and an idle lock of 0 reads as off', () => {
  const entry = (action: string, entity_type: string, details: object) =>
    ({ action, entity_type, entity_label: 'sara', details: JSON.stringify(details) })
  const paused = entry('wrong_password', 'user', { wait_seconds: 1 })
  const idle = entry('update', 'setting', { key: 'idle_lock_minutes', from: '0', to: '2' })
  const off = entry('update', 'setting', { key: 'idle_lock_minutes', from: '15', to: '0' })

  expect(auditSentence(paused, ar)).toBe('كلمة مرور خاطئة لـ sara؛ أُوقف الدخول ثانية واحدة')
  expect(auditSentence(paused, en)).toBe('wrong password for sara; sign-in paused for 1 second')
  expect(auditSentence(idle, ar)).toBe('غيّر مدة القفل عند عدم الاستخدام من متوقفة إلى دقيقتين')
  expect(auditSentence(off, en)).toBe('changed the idle lock time from 15 minutes to off')
})

test('a negative amount in the Arabic activity log keeps its minus sign in front', () => {
  expect(ar.audit.formatAmount('-1000.00')).toBe('⁦-1,000⁩')
  expect(ar.audit.formatAmount('12000.50')).toBe('12,000.50')
  expect(en.audit.formatAmount('-1000.00')).toBe('-1,000')
})
