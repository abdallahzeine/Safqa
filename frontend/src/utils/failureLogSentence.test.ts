import { expect, test } from 'vitest'
import { ar } from '../i18n/ar'
import { en } from '../i18n/en'
import { failureLogSentence } from './failureLogSentence'

// The (kind, code) pairs the backend really writes to the failure log (src-tauri/src: register.rs,
// daily_backup.rs, failure_log.rs, print_commands.rs). Listed here by hand so a pair that loses its
// sentence in either language fails, instead of being skipped because it left the translation table.
const backendPairs: Array<[string, string]> = [
  ['secondary_backup_failed', 'invalid_backup'],
  ['secondary_backup_failed', 'database_busy'],
  ['secondary_backup_failed', 'storage_error'],
  ['secondary_backup_failed', 'storage_full'],
  ['secondary_backup_failed', 'internal'],
  ['secondary_backup_failed', 'pruning_warnings'],
  ['daily_backup_failed', 'invalid_backup'],
  ['daily_backup_failed', 'database_busy'],
  ['daily_backup_failed', 'storage_error'],
  ['daily_backup_failed', 'storage_full'],
  ['daily_backup_failed', 'internal'],
  ['daily_backup_failed', 'validation'],
  ['daily_backup_pruning', 'pruning_warnings'],
  ['startup_recovery', 'missing_database'],
  ['startup_recovery', 'corrupt_database'],
  ['startup_recovery', 'newer_schema'],
  ['startup_recovery', 'migration_failed'],
  ['startup_recovery', 'replacement_interrupted'],
  ['startup_recovery', 'storage_error'],
  ['print_failed', 'printer_missing'],
  ['print_failed', 'print_failed'],
  ['print_failed', 'printer_offline'],
  ['print_failed', 'printer_paper_out'],
  ['print_failed', 'printer_timeout'],
  ['register_receipt', 'closed_expected_mismatch'],
  ['receipt_settings', 'default_used'],
]

test.each(backendPairs)('%s/%s has its own sentence in English and in Arabic', (kind, code) => {
  for (const t of [en, ar]) {
    const sentence = failureLogSentence({ kind, code }, t)
    expect(sentence.trim()).not.toBe('')
    expect(sentence).not.toBe(code)
  }
})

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
  ['print_failed', 'printer_offline',
    'The printer was off or not connected.',
    'كانت الطابعة مطفأة أو غير موصولة.'],
  ['print_failed', 'printer_paper_out',
    'The printer was out of paper or the paper was stuck.',
    'نفد الورق من الطابعة أو علق فيها.'],
  ['print_failed', 'printer_timeout',
    "The printer didn't print in time, so the print was cancelled.",
    'لم تطبع الطابعة في الوقت المحدد فأُلغيت الطباعة.'],
])('%s/%s reads exactly as the owner is meant to see it', (kind, code, english, arabic) => {
  expect(failureLogSentence({ kind, code }, en)).toBe(english)
  expect(failureLogSentence({ kind, code }, ar)).toBe(arabic)
})

test('falls back to the code for unknown kinds, unknown codes, and object prototype keys', () => {
  for (const t of [en, ar]) {
    expect(failureLogSentence({ kind: 'future_kind', code: 'new_code' }, t)).toBe('new_code')
    expect(failureLogSentence({ kind: 'daily_backup_failed', code: 'future_code' }, t)).toBe('future_code')
    expect(failureLogSentence({ kind: 'toString', code: 'valueOf' }, t)).toBe('valueOf')
    expect(failureLogSentence({ kind: 'daily_backup_failed', code: 'constructor' }, t)).toBe('constructor')
  }
})
