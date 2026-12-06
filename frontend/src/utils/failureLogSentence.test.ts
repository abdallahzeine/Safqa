import { expect, test } from 'vitest'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { failureLogSentence } from './failureLogSentence'

test.each([
  ['daily_backup_failed', 'invalid_backup',
    "Today's backup copy failed. The backup location is invalid.",
    'تعذّر إنشاء النسخة الاحتياطية لليوم. مكان حفظ النسخة غير صالح.'],
  ['daily_backup_failed', 'storage_error',
    "Today's backup copy failed. The storage is unavailable.",
    'تعذّر إنشاء النسخة الاحتياطية لليوم. التخزين غير متاح.'],
  ['daily_backup_pruning', 'pruning_warnings',
    'Some old backup copies could not be cleaned up.',
    'تعذّر تنظيف بعض النسخ الاحتياطية القديمة.'],
  ['startup_recovery', 'corrupt_database',
    'The shop database is damaged.',
    'قاعدة بيانات المحل تالفة.'],
  ['print_failed', 'printer_missing',
    'The selected printer was not found.',
    'لم يتم العثور على الطابعة المحددة.'],
  ['print_failed', 'print_failed',
    'The document could not be printed.',
    'تعذّرت طباعة المستند.'],
  ['future_kind', 'new_code', 'new_code', 'new_code'],
  ['daily_backup_failed', 'future_code', 'future_code', 'future_code'],
])('translates %s/%s in English and Arabic', (kind, code, english, arabic) => {
  expect(failureLogSentence({ kind, code }, en)).toBe(english)
  expect(failureLogSentence({ kind, code }, ar)).toBe(arabic)
})
