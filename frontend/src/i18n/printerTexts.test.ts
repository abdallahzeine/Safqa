import { expect, test } from 'vitest';
import { ar } from './ar';
import { en } from './en';

test('the three printer errors read as the plan says, in English and Arabic', () => {
  expect(en.errors.printer_offline).toBe('The printer is off or not connected. Check it, then try again.');
  expect(en.errors.printer_paper_out).toBe(
    'The printer is out of paper or the paper is stuck. Check it, then try again.',
  );
  expect(en.errors.printer_timeout).toBe(
    "The printer didn't print in time, so the print was cancelled. Check that it's on and has paper, then try again.",
  );
  expect(ar.errors.printer_offline).toBe('الطابعة مطفأة أو غير موصولة. تحقّق منها ثم حاول مرة أخرى.');
  expect(ar.errors.printer_paper_out).toBe('نفد الورق من الطابعة أو علق فيها. تحقّق منها ثم حاول مرة أخرى.');
  expect(ar.errors.printer_timeout).toBe(
    'لم تطبع الطابعة في الوقت المحدد فأُلغيت الطباعة. تحقّق من أنها تعمل وفيها ورق ثم حاول مرة أخرى.',
  );
});

test('the three printer failures read as the plan says in the failure log, in English and Arabic', () => {
  const english = en.failureLog.messages.print_failed;
  const arabic = ar.failureLog.messages.print_failed;
  expect(english.printer_offline).toBe('The printer was off or not connected.');
  expect(english.printer_paper_out).toBe('The printer was out of paper or the paper was stuck.');
  expect(english.printer_timeout).toBe("The printer didn't print in time, so the print was cancelled.");
  expect(arabic.printer_offline).toBe('كانت الطابعة مطفأة أو غير موصولة.');
  expect(arabic.printer_paper_out).toBe('نفد الورق من الطابعة أو علق فيها.');
  expect(arabic.printer_timeout).toBe('لم تطبع الطابعة في الوقت المحدد فأُلغيت الطباعة.');
});
