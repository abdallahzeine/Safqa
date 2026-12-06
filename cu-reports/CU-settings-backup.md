# CU-settings-backup

- Tester: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS. Backups and recovery reproduced the baseline. Closing during payment silently discarded the cash received.

## 1. Results

All-time baseline verified in the main shop before changes.

| Measure | Before B3 | After B3 | After B6 | B7 after app recovery | B7 after safety copy-back | Final after B9 |
|---|---:|---:|---:|---:|---:|---:|
| Reports sales total (SYP) | 67500.00 | 67500.00 | 67500.00 | 67500.00 | 67500.00 | 67500.00 |
| Active sales | 18 | 18 | 18 | 18 | 18 | 18 |
| Open debts (SYP) | 62989.50 | 62989.50 | 62989.50 | 62989.50 | 62989.50 | 62989.50 |
| Drawer #3 expected (SYP), open | 30000.00 | 30000.00 | 30000.00 | 30000.00 | 30000.00 | 30000.00 |

| ID | Check | Expected | What happened | Result |
|---|---|---|---|---|
| B1 | Settings and receipt | Edits appear and persist | All five settings persisted, and receipt #14 showed both edited lines. Currency silently relabeled 67500.00 in history and 4000.00 on receipt #14 from SYP to USD. No warning or conversion. Returned every setting to its original value. | PASS |
| B2 | Manual backup and cancel | Backup exists and cancel is quiet | Cancel returned to Settings silently. Saving showed the full output path for shop-1.sqlite3. | PASS |
| B3 | Restore after a later sale | Sign-in required, later sale gone, baseline restored | Owner sold one Soap Bar by card, 4000.00 SYP, order #21, fully paid and no customer. Restore immediately reopened sign-in. Owner signed in, History began at #20 and #20 and #16 were still cancelled. All four baseline figures matched. | PASS |
| B4 | Wrong password and invalid file | Plain-language errors | Settings did not ask for a password after owner sign-in. The PDF was refused with an Arabic invalid-backup toast. First-open restore refused a wrong password with an Arabic incorrect-credentials toast and allowed retry. | PASS |
| B5 | Automatic daily backup | Daily file exists in shop folder | 212992-byte auto-20261123-155217-8c94643d-fde7-49c3-b135-1ad661a363d3.sqlite3 present under shop/backups/daily. It existed before #21. | PASS |
| B6 | First-open restore | Owner can sign in and data matches | Restored into side-restore and signed in. All four figures matched. The same backup with a date in Settings showed Unknown here. | PASS |
| B7 | Damaged database recovery | Actionable screen, Retry, restore, shop put back | Verified the whole-shop safety copy before truncation. Recovery wrongly described an interrupted restore/import. Retry said the problem remained. Restoring shop-1 returned to sign-in and all four figures matched. Put the copied shop back and verified sign-in and the same figures again. | PASS |
| B8 | Force-kill during normal use | Saved data stays intact | Force-stopped with one unpaid Soap Bar at 4000.00 SYP in the cart. Owner signed back in. The cart and all four baseline figures survived. | PASS |
| B9 | Close with payment open | Disposition of pending payment is clear | Entered 5000.00 cash received for a 4000.00 sale and a draft note. Window X closed immediately without warning. On reopening, the cart and note survived, but received cash was blank and the displayed 1000.00 change was gone. No sale or drawer movement was recorded. | FAIL |

**Count:** 8 PASS, 1 FAIL.

## 2. Bugs

### Currency edits relabel historical money

- Severity: Major.
- Screen: Settings, Sales History, and receipt preview.
- Steps to repeat: On a shop with SYP sales, enter USD in Settings and save. Open History and preview receipt #14.
- Expected / Actual: The shop should make clear which amounts the change will affect before saving. This change silently showed 67500.00 USD in History and 4000.00 USD on a past receipt for a sale made in SYP. The numeric amounts stayed the same.

### Pending cash received disappears on window close

- Severity: Minor.
- Screen: New Sale payment dialog.
- Steps to repeat: Add Soap Bar, open the cash payment dialog, enter 5000.00 received and a note, then close using the window X. Reopen, sign in, and open payment again.
- Expected / Actual: Preserve the tender entry or warn before discarding it. The cart and note came back, but the tender and change were gone without feedback. The payment was unconfirmed and no sale posted.

### Recovery identifies damage as an interrupted restore or import

- Severity: Minor.
- Screen: Startup recovery.
- Steps to repeat: Close Safqa, copy the shop, truncate the test database to 4096 bytes, then reopen and click Retry.
- Expected / Actual: Explain that Safqa could not open the shop data. The banner instead said a restore or import was interrupted. Retry correctly said the problem was still present and the backup option worked.

### The backup date goes missing where it matters most

- Severity: Minor.
- Screen: First-open and recovery restore confirmation.
- Steps to repeat: Save shop-1.sqlite3 in Settings. Choose it from Settings, then choose it on first open and recovery.
- Expected / Actual: The same file should show the same backup date in each flow. Settings showed a date and time, while the other two screens showed Unknown. Recovery still warned that everything after that date would be replaced.

## 3. Where a user feels lost or annoyed

- Settings: Silently changing the label on old sales and receipts can make a shop worker think historical amounts were converted or recorded in the wrong currency.
- Recovery: The banner blames an interrupted operation the worker may never have started. Retry adds that the problem remains, and the only next step offered is selecting a backup file. The daily copy is not surfaced there.
- First-open restore and recovery: Unknown date makes the worker guess how much work they will lose. The plain shop-1 filename gives no date clue.
- Settings restore: The destructive warning names the file and date but gives no shop name or counts, so there is little to cross-check. The dialog then goes straight to sign-in without a distinct success message.
- Payment: Window X gives no warning that the cash entry will disappear. Because the cart and note come back, the worker could assume the tender was also retained.
- File pickers: Native picker labels such as Save, Open and Cancel appeared in English during the Arabic flow. The invalid-file and wrong-password errors were understandable in Arabic, but were displayed in a toast away from the relevant control.
- Settings: The save toast used the previous language when switching languages, displaying Arabic after switching to English and Saved after switching back.

## 4. Good things worth keeping

- Cancelling the file picker returned quietly. A successful backup showed exactly where the file went.
- The in-app restore warning states that later data will be replaced and that everyone needs to sign in again. The recovery screen uses short Arabic guidance and explicitly suggests the latest copy on a USB stick.
- Both credentials errors and the wrong-file error were understandable. The owner could correct the password without reselecting the backup.
- The unpaid cart survived both a force-stop and a normal close. A normal close did not record an unconfirmed payment.

## 5. Not tested, and why

- Used the built-in receipt preview for the edited receipt lines. No new PDF was needed.
- Verified auto-print persisted in Settings. Automatic printing itself was covered by the selling category. The only completed sale here was after turning auto-print off.
- Observed sign-out in the single app window and successful re-login. There was no concurrent second session to observe.
- Confirmed the existing daily file by its name, date and size. This test did not recreate the first sale of the day or restore that daily file.

## 6. Handoff to the next tester

- Main shop is healthy at %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa was closed with X and no Safqa process remained.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both verified after recovery. temp1 / tempfinal123 / cashier (User) / off and owner2 / owner2345 / owner (Admin) / off, inherited from prior handoff.
- Six active products in SYP. أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- Sales #1–#20 remain, gross face value 74000.00. Exactly #20 and #16 were cancelled per the incoming handoff. Final History still showed both; #21 was removed by the restore. Reports shows 18 active sales totaling 67500.00 SYP.
- Six open debts, four customers with a balance, total verified 62989.50 SYP. Inherited balances are أحمد 51500.00, Ahmad 5000.00, اختبار الصندوق 3989.50, and احمد 2500.00. محمد and Sara have zero balances.
- Drawer #3 OPEN, starting and expected 30000.00 SYP. The 4000.00 cash sale and 4000.00 refund offset. Drawer #2 CLOSED, starting 30000.00, expected and counted 30250.25. Drawer #1 CLOSED, starting 50000.00, expected 77500.50, counted 76500.50. Closed-session amounts are from the prior handoff.
- Both active carts were verified empty. The temporary payment note was cleared with the item. No test sale or drawer movement remains.
- Settings are متجر صفقة, Arabic RTL, SYP, auto-print OFF, header متجر صفقة and footer شكراً لكم.
- Manual backup is at %LOCALAPPDATA%\Temp\safqa-cu\backups\shop-1.sqlite3. The first-open restore and the verified pre-recovery copy remain in side-restore and shop-before-recovery under the test root.
- The end state matches the plan and the four figures in the previous handoff.
