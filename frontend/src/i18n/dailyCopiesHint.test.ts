import { expect, test } from 'vitest';
import { ar } from './ar';
import { en } from './en';

test('the restore screen hint says how far the daily copies reach, in English and Arabic', () => {
  expect(en.backup.dailyCopiesHint).toBe(
    'A copy is saved before the first change each day and after each drawer close. One copy is kept for each of the last 30 days the shop was used, and one for each of the last 12 months. Select a copy to restore it.',
  );
  expect(ar.backup.dailyCopiesHint).toBe(
    'تُحفظ نسخة قبل أول تغيير في كل يوم وبعد كل إغلاق للصندوق. تُحفظ نسخة لكل يوم من آخر 30 يوم عمل، ونسخة لكل شهر من آخر 12 شهرًا. اختر نسخة لاستعادتها.',
  );
});

test('the day end hint no longer says the daily copies follow calendar days', () => {
  expect(en.settingsPage.dayEndsHint).toBe('For shops open after midnight. Sales before this time count as the previous day.');
  expect(ar.settingsPage.dayEndsHint).toBe('للمحلات التي تعمل بعد منتصف الليل. المبيعات قبل هذا الوقت تُحسب من اليوم السابق.');
});
