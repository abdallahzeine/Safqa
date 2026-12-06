# CU-drawer

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS. Close-out reconciles with the recorded ledger, but checkout again accepted cash 0.01 short and the printout used an extra sheet.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| D1 | Opening balance | Match the selling tally | Cashier saw #1 open with 50000.00 starting cash, 13250.25 cash sales across four entries, and zero debt collections, cash in and cash out. Expected 63250.25 matched. | PASS |
| D2 | Sales, debt collection and movements | Record exact cash and reject invalid withdrawals | Made two cash sales, one card sale, collected 1250.25 in cash from أحمد, moved 20000.00 in and 15000.00 out. Blank reason, letters and negative amount were blocked. #10 accepted 3999.99 and credited 4000.00 to the drawer. | FAIL |
| D3 | Close 1000.00 short | Show exact expected, counted and difference | Live dialog and close confirmation showed expected 77500.50, counted 76500.50 and shortage −1000.00. The calculation matched all recorded components. | PASS |
| D4 | Print close-out | Save and inspect a readable PDF | Microsoft Print to PDF saved drawer-closeout.pdf. Page 1 had all correct values and the Arabic header and footer were readable without visible clipping. Most labels were English, operator was shown as ID 2, and page 2 was blank. | PARTIAL |
| D5 | Cash, card and pay later with the drawer closed | Observe and understand each outcome | Cash #13 saved outside any drawer and showed an Arabic warning after saving. Card #14 and pay-later #15 saved with normal success feedback and brought no cash into the drawer. #1 close-out stayed unchanged. | PASS |
| D6 | New drawer and session history | Open with 30000.00 and retain correct #1 figures | Cashier opened #2 at 30000.00 with no movements. The history table showed #1 with starting 50000.00, expected 77500.50, counted 76500.50 and difference −1000.00. | PASS |
| D7 | Normal close and restart | Preserve the open drawer and amounts | Closed with the window X, relaunched with the same data directory, signed in as cashier and saw #2 still open with 30000.00 starting and expected and no movements. | PASS |
| D8 | Cashier compared with owner | Both can operate Register | Cashier successfully opened, closed, moved cash and printed, and could see history. On #2, owner saw the same cash-in, cash-out, close, print and history controls. Owner opened the close dialog and cancelled. | PASS |

## HAND TALLY

| Action by cashier | Amount | Drawer #1 change | Expected after |
| --- | ---: | ---: | ---: |
| Selling handoff | 63250.25 | — | 63250.25 |
| #10 Soap × 1 cash, entered 3999.99, recorded 4000.00 | 4000.00 | +4000.00 | 67250.25 |
| #11 Soap × 1 cash, exact | 4000.00 | +4000.00 | 71250.25 |
| #12 Soap × 1 card | 4000.00 | 0.00 | 71250.25 |
| Cash debt payment on #6, أحمد | 1250.25 | +1250.25 | 72500.50 |
| Cash in, فكة إضافية | 20000.00 | +20000.00 | 92500.50 |
| Cash-out attempts, blank reason, letters, negative | — | 0.00 | 92500.50 |
| Cash out, شراء مستلزمات | 15000.00 | −15000.00 | 77500.50 |
| Close #1, counted | 76500.50 | Closed | 77500.50 |
| #13 Soap × 1 cash, exact, outside any drawer | 4000.00 | 0.00 | Closed |
| #14 Soap × 1 card, drawer closed | 4000.00 | 0.00 | Closed |
| #15 Soap × 1 pay later, اختبار الصندوق | 4000.00 debt, 0.00 paid | 0.00 | Closed |
| Open drawer #2 | 30000.00 starting | — | 30000.00 in #2 |

Drawer #1 expected 50000.00 + 21250.25 cash sales + 1250.25 cash debt payments + 20000.00 cash in − 15000.00 cash out = 77500.50. Counted 76500.50, difference 76500.50 − 77500.50 = −1000.00. The hand count was entered as planned relative to the app's expectation. Counting the entered tenders and returned change for all sales would put the pre-close expectation at 77500.48 because #2 and #10 each overstated cash by 0.01.

## 2. Bugs

### 0.01 short cash saves as fully paid
- Severity: Critical.
- Screen: Selling → Cash.
- Steps to repeat: Add one Soap Bar at 4000.00, open cash checkout, enter 3999.99 in cash received and press Confirm Sale.
- Expected / Actual: Refuse the payment and explain the shortfall. Confirm stayed active, change showed zero and #10 recorded 4000.00 paid. Drawer cash sales included all 4000.00.

### Closed-drawer warning comes after the cash sale saves
- Severity: Major.
- Screen: Selling → Cash with no open drawer.
- Steps to repeat: Close Register, enter a 4000.00 cash sale and confirm.
- Expected / Actual: A cashier can see the drawer is closed before accepting cash and decide where to record it. #13 looked like a normal checkout and already saved by the time a yellow warning explained it was outside the drawer. A green success toast appeared alongside it.

### Close-out prints an extra blank sheet
- Severity: Minor.
- Screen: Register → Close drawer → Print close-out report.
- Steps to repeat: Print the closed #1 report using Microsoft Print to PDF and open the result.
- Expected / Actual: A short report fits on one sheet. The receipt occupied a narrow block low on the left with a large blank area above, plus an entirely blank second sheet. All amounts fit without visible cutting.

### Close-out receipt mixes languages and uses numeric staff IDs
- Severity: Minor.
- Screen: Close-out PDF.
- Steps to repeat: Print the receipt in the Arabic shop and read the labels and staff fields.
- Expected / Actual: Readable Arabic labels and cashier names. The header and footer were Arabic, most fields were English, and Opened by and Closed by both showed 2. The app's movement list also displayed “Debt payment” in English beside أحمد.

### Counted cash comes prefilled with expected cash
- Severity: Minor.
- Screen: Register → Close drawer.
- Steps to repeat: Open the close dialog. Observe the counted field and Confirm button before entering a count.
- Expected / Actual: Prompt the cashier to enter the actual count. The field already contained 77500.50 and the difference already showed a match, with the confirmation enabled. A rushed cashier could confirm the default.

## 3. Where a user feels lost or annoyed

- Register and Payments sit behind nearby unlabeled icons. I opened Payments first. The icon tooltip can sit across the page content.
- Cash-out put an inline message under the missing reason and disabled Confirm. The amount error covered both letters and negative cash with the same wording, and the dialog moved when the message appeared.
- The Register calls the printable section a close-out report even while the drawer is open. Session history was below the movements panel and needed scrolling after opening #2.
- In checkout, “paid” stayed at 4000.00 beside 3999.99 received, with no visible shortage. Cash outside the drawer yielded both green and yellow messages after it saved.
- The English print interface interrupts the Arabic flow. The PDF prints 12:52 as the opening time, while Register displayed 3:52 PM on the same day, with no timezone shown on the PDF.

## 4. Good things worth keeping

- Register separates cash sales, collections and cash movements, and lists the movement reasons. The recorded expected balance updated after each valid movement.
- Close-out preview updated the shortage live and marked it red. The archive matched the close confirmation and persisted after opening the next drawer.
- Ahmad's payment appeared in his history immediately. The cashier completed the full drawer workflow with their own login.

## 5. Not tested, and why

- No physical receipt printer was available. Both pages of the saved Microsoft Print to PDF output were rendered and inspected.
- Owner access was checked against the cashier controls and by opening and cancelling the close dialog. The owner did not submit a second close or add test movements to the new drawer.
- Computer-use foreground capture briefly failed after restart. Reconnected to the same window and completed the verification.

## 6. Handoff to the next tester

- Shared shop at %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa was closed with the window X.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both signed in successfully. temp1 / tempfinal123 / cashier (User) / off, and owner2 / owner2345 / owner (Admin) / off, inherited from auth.
- Six active products as in the selling handoff. أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- 15 sales, #1–#15, gross 60000.00. Six new orders, each one Soap Bar at 4000.00. See the hand tally for methods and drawer attribution. No cancellations.
- Debts verified after restart. أحمد on #6 now owes 2749.75 after a 1250.25 cash payment on drawer #1. Sara on #7 still owes 2749.75. اختبار الصندوق on #15 owes 4000.00 from the closed-drawer pay-later check. Total open debt 9499.50.
- Drawer #1 is CLOSED. Starting 50000.00, expected 77500.50, counted 76500.50, difference −1000.00. Orders #1 and #13 were cash outside any drawer.
- Drawer #2 is OPEN. Starting and expected are both 30000.00. No movements. Verified as cashier after restart and as owner before closing.
- Owner and cashier carts both verified empty after restart. Inherited empty carts for disabled accounts.
- Settings carried forward from selling. متجر صفقة, Arabic RTL, SYP and auto-print OFF. No settings edits.
- End state matches the plan. Close-out PDF at %LOCALAPPDATA%\Temp\safqa-cu\prints\drawer-closeout.pdf.
