# CU-history-reports

Tester / date: Codex / 2026-11-23  
Overall: **WORKS WITH PROBLEMS**. 4 PASS, 5 FAIL. The two cancellations reconciled. The payment split overstates cash, and the printed receipt omits its item and totals.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| H1 | History order, search and filters | Newest first, search by order or customer, date and method filters | Orders #19–#1 were newest first. Search for 4 returned #14 and #4. Search for محمد returned zero, although #16 was his. Card isolated #14, #12, #9, #8 and #5 (20000.00). Custom November 22 yielded zero. Method options were Cash, Card and Other. | FAIL |
| H2 | Sale details and receipt reprint | Show items and payments, reprint a usable receipt | Cashier opened #4 and saw one Soap Bar and 4000.00 total and cash paid. The receipt preview omitted 1000.01 change. The saved one-page PDF contained only the shop, order and timestamp, and column headings. The item, amounts and footer were absent. | FAIL |
| H3 | Owner cancels cash and pay-later orders | Confirm, keep cancelled rows, deduct refund from drawer, clear debt, hide action from cashier | Cashier had View and Print, with no Cancel on #4. Owner added #20 in drawer #3, then confirmed cancellations of #20 and #16. Both remained visible and marked cancelled. Drawer went from 34000.00 to 30000.00, with a 4000.00 withdrawal linked to #20. محمد went from 2500.00 to zero and his debt row became cancelled. | PASS |
| H4 | Reports periods and reconciliation | Correct totals, counts, average, payment split, collections and top items | Today, This week, This month and November 23–23 gave the expected sales, count, average and top items. Reversed November 23–22 rejected with a generic validation error. Cash showed 47500.00 versus 29250.25 recorded, and the report omitted a separate 4260.75 debt collection figure. See arithmetic below. | FAIL |
| H5 | Cancelled sales in Reports | Exclude from active results or show clearly | 18 active orders totaling 67500.00 at a 3750.00 average. Soap 15 / 60000.00, Water 3 / 7500.00. Separate cancellation section showed 2 / 6500.00. Both cancelled rows still appeared in History. | PASS |
| H6 | Print and inspect the report | Readable PDF with the report details | Microsoft Print to PDF created two sheets. Content was tiny and flush against the right edge, with Arabic labels touching or partly cut by that edge. Sheet two was entirely blank. The report totals matched those on screen, including the incorrect payment split. | FAIL |
| H7 | Payments history clarity | Make it clear what each payment represents | Payments showed 17 entries labeled as orders and called checkout payments and debt collections alike Sale. The 53511.00 total reconciled as money received, but the screen called it total revenue. No clear way to identify debt collections from the labels. | FAIL |
| H8 | Empty report period | Clearly tell the owner there were no sales | Custom November 22–22 displayed “لا توجد مبيعات مسجلة لهذه الفترة.” The Print button was absent for the empty period. | PASS |
| H9 | Date and time | History and receipts agree with PC time and Asia/Damascus | On November 23 the PC was UTC+03:00, matching Damascus for the tested date. PC showed 16:28 before the new sale. The live receipt and History both showed #20 at 4:28 PM on November 23. History, preview and the printed header for #4 all showed 3:54 PM that same day. | PASS |

### Reconciliation before cancellation

All amounts are SYP. Source: selling, drawer and debts hand tallies. Debt payment rows show the payment in the Paid column. Debt is the amount originated at checkout.

| Entry | Item or customer | Method | Sale total | Paid | Debt | Cash drawer |
| --- | --- | --- | ---: | ---: | ---: | --- |
| Sale #1 | Soap Bar | Cash (outside drawer) | 4000.00 | 4000.00 | 0.00 | — |
| Sale #2 | Soap Bar | Cash (0.01 short) | 4000.00 | 4000.00 | 0.00 | #1 |
| Sale #3 | Soap Bar | Cash | 4000.00 | 4000.00 | 0.00 | #1 |
| Sale #4 | Soap Bar | Cash | 4000.00 | 4000.00 | 0.00 | #1 |
| Sale #5 | Soap Bar | Card | 4000.00 | 4000.00 | 0.00 | — |
| Sale #6 | Soap Bar / أحمد | Pay later | 4000.00 | 0.00 | 4000.00 | — |
| Sale #7 | Soap Bar / Sara | Part cash | 4000.00 | 1250.25 | 2749.75 | #1 |
| Sale #8 | Soap Bar | Card | 4000.00 | 4000.00 | 0.00 | — |
| Sale #9 | Soap Bar | Card | 4000.00 | 4000.00 | 0.00 | — |
| Sale #10 | Soap Bar | Cash (0.01 short) | 4000.00 | 4000.00 | 0.00 | #1 |
| Sale #11 | Soap Bar | Cash | 4000.00 | 4000.00 | 0.00 | #1 |
| Sale #12 | Soap Bar | Card | 4000.00 | 4000.00 | 0.00 | — |
| Sale #13 | Soap Bar | Cash (outside drawer) | 4000.00 | 4000.00 | 0.00 | — |
| Sale #14 | Soap Bar | Card | 4000.00 | 4000.00 | 0.00 | — |
| Sale #15 | Soap Bar / اختبار الصندوق | Pay later | 4000.00 | 0.00 | 4000.00 | — |
| Sale #16 | Water Bottle / محمد | Pay later | 2500.00 | 0.00 | 2500.00 | — |
| Sale #17 | Water Bottle / Ahmad | Pay later | 2500.00 | 0.00 | 2500.00 | — |
| Sale #18 | Water Bottle / احمد | Pay later | 2500.00 | 0.00 | 2500.00 | — |
| Sale #19 | Water Bottle / ahmad | Pay later | 2500.00 | 0.00 | 2500.00 | — |
| Debt payment on #6 | أحمد | Cash | — | 1250.25 | — | #1 |
| Debt payment on #7 | Sara | Card | — | 2749.75 | — | None |
| Debt payment on #6 | أحمد | Cash | — | 250.25 | — | #2 |
| Debt payment on #15 | اختبار الصندوق | Cash | — | 10.50 | — | None (closed) |

Sales: 15 × 4000 + 4 × 2500 = 70000.00. Count 19, average 70000 ÷ 19 = 3684.21. Checkout cash (recorded) = 7 × 4000 + 1250.25 = 29250.25. Card = 5 × 4000 = 20000.00. New debt = 2 × 4000 + 2749.75 + 4 × 2500 = 20749.75. Sum = 70000.00. Orders #2 and #10 each recorded 0.01 more than tendered, so net checkout cash actually entered less change was 29250.23. Debt collected = 1250.25 + 2749.75 + 250.25 + 10.50 = 4260.75 (1511.00 cash, 2749.75 card). Open debts = 20749.75 + 49000.50 manual − 4260.75 = 65489.50. Top items: Soap Bar 15 / 60000.00, Water Bottle 4 / 10000.00. Drawer #3 expected 30000.00.

The Payments total of 53511.00 equals 29250.25 checkout cash + 20000.00 checkout card + 4260.75 debt collections. Its 17 entries are 13 paid-at-checkout orders, including partial #7, plus 4 collections. The Payments total reconciled to the recorded ledger.

The Reports chart instead showed cash 47500.00 (68%), card 20000.00 (29%) and Other 2500.00 (4%). Those figures reconcile as whole sale totals grouped by the method displayed in History. The Cash gap is 47500.00 − 29250.25 = 18249.75, the unpaid portions assigned to Cash. The remaining 2500.00 of the 20749.75 booked debt was assigned to Other (#16). The chart calls this a payment-method split, so it makes the owner think unpaid money came in. The report's 53511.00 received total combines collections and checkout. The separate 49000.50 manual-debt figure is debt created.

### Reconciliation after cancellation

Owner added #20, one Soap Bar, 4000.00 total, exactly 4000.00 tendered and paid, zero debt, drawer #3. History showed 20 orders / 74000.00 before the cancellations. Cancelling #20 and the wholly unpaid #16 removed 4000.00 + 2500.00 = 6500.00 from active sales. That leaves 74000.00 − 6500.00 = 67500.00, 20 − 2 = 18 orders, and 67500.00 ÷ 18 = 3750.00. Soap remained at 15 × 4000.00 = 60000.00. Water fell to 3 × 2500.00 = 7500.00. Reports matched all four checks and showed 2 cancellations totaling 6500.00.

Drawer #3 moved from 30000.00 to 30000.00 + 4000.00 = 34000.00 after #20, then back to 30000.00 after the 4000.00 refund. #16 was unpaid and generated no cash refund. Outstanding debt moved from 65489.50 to 65489.50 − 2500.00 = 62989.50, with six open debt rows across four customers.

The remaining active split is 29250.25 cash + 20000.00 card + 18249.75 new debt = 67500.00. Reports still showed 47500.00 cash and 20000.00 card. The original four collections total 4260.75. The displayed total received remained 53511.00 after the matching 4000.00 sale and refund and the zero-paid cancellation.

## 2. Bugs

### Payment chart counts unpaid balances as cash
- Severity: Critical.
- Screen: Reports → Payment method distribution.
- Steps to repeat: On this fixture open Today before the two cancellations and compare the chart against History details and the reconciliation.
- Expected / Actual: Show cash 29250.25, card 20000.00 and pay later 20749.75. The chart showed cash 47500.00, card 20000.00 and Other 2500.00. After the cancellations, the chart showed just cash and card even though 18249.75 of active sales was booked as debt.

### Reports omits the debt collection total
- Severity: Major.
- Screen: Reports → Payments received.
- Steps to repeat: Open Today after the four debt payments in the reconciliation.
- Expected / Actual: Show 4260.75 collected from debt. The only matching area shows the combined receipts of 53511.00. An owner cannot tell how much customers paid back directly from Reports.

### Receipt reprint drops the item and payment figures
- Severity: Major.
- Screen: History → #4 → View → Reprint receipt → Print.
- Steps to repeat: Select Microsoft Print to PDF with default portrait settings and open the saved file.
- Expected / Actual: Print the visible Soap Bar line, the 4000.00 total and payment, and 1000.01 change. The on-screen preview already omitted change. The file contained only the shop heading, timestamp, order number and column headings, with the remaining page blank.

### History cannot find a known customer
- Severity: Major.
- Screen: History → Search.
- Steps to repeat: Search for محمد with all methods and statuses and Today selected on November 23.
- Expected / Actual: Find #16. There were zero matches. The placeholder offers order number or cashier only.

### Payments gives sales and collections the same label
- Severity: Major.
- Screen: Payments → All time.
- Steps to repeat: Compare the 10.50 collection on #15 with the 4000.00 card checkout on #14.
- Expected / Actual: Distinguish debt collection from checkout payment. Both display Sale, and the count of 17 is labeled orders.

### Report print uses a second blank sheet and crowds the right edge
- Severity: Minor.
- Screen: Reports → Print report.
- Steps to repeat: Print Today after the cancellations using Microsoft Print to PDF with default portrait settings and read both pages.
- Expected / Actual: Fit the short report on one readable sheet with margins. The tiny first-page content reached the paper edge, with rightmost text cut close or partially clipped. Page two was blank.

### Date entry produces multiple generic errors
- Severity: Minor.
- Screen: History and Reports → Custom range.
- Steps to repeat: Type the year, month and day using the segmented inputs, or set the start date after the end date.
- Expected / Actual: Wait for a finished valid date and explain a reversed range at the fields. Generic red messages fired while typing and could remain after the range produced correct results. The reversed range said some values were invalid and offered Retry without naming the date problem.

## 3. Where a user feels lost or annoyed

- History calls some fully unpaid orders Cash and another Other. Staff have to cross-check the debt-status badge before answering whether any money changed hands. Searching 4 also returns #14, and no exact-order option was visible.
- History reprint takes a second click from the receipt, then moves into English print and save dialogs. The print failure is visible in the preview but there is no in-app explanation.
- The cancellation prompt names the order and says it stays in History. It omits the amount that must be handed back and whether a customer's debt will be cleared. Register labels the withdrawal reason “Cancel sale #20” in English.
- Reports leaves raw English period keys such as today, this_week, this_month and custom under the Arabic summary. The dates use English-style segments and the calendar uses English labels.
- Payments uses an unlabeled sidebar icon until the tooltip appears. The count and revenue labels read like sales figures even when the rows include repayment activity.

## 4. Good things worth keeping

History keeps cancelled orders visible with a clear status. The report keeps them out of active totals and shows their count and value in a separate panel. The drawer keeps both the original sale and the matching refund linked to #20. Top-item quantities and revenue reconciled before and after. The empty report uses clear Arabic.

## 5. Not tested, and why

Both PDFs were printed through Microsoft Print to PDF and every saved page was rendered for inspection. No physical printer was available. Date checks used the shared fixture on November 23 in a UTC+03:00 PC session. No clock, timezone or settings changes were made.

## 6. Handoff to the next tester

- Shared shop: %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa was closed with the window X and the window was verified gone.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both signed in. temp1 / tempfinal123 / cashier (User) / off. owner2 / owner2345 / owner (Admin) / off. The disabled statuses are from the prior handoff.
- Six active products, all in SYP. أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- History retains #1–#20. Gross face value 74000.00. Exactly #20 (owner, one Soap Bar, exact 4000.00 cash, drawer #3) and #16 (owner, one Water Bottle, 2500.00 fully unpaid for محمد) are cancelled, totaling 6500.00. Reports shows 18 active sales totaling 67500.00.
- Open debts total 62989.50. أحمد 51500.00 (2499.50 on #6 plus 49000.50 manual), Ahmad 5000.00 (#17 and #19), اختبار الصندوق 3989.50 (#15), احمد 2500.00 (#18). محمد has zero after #16 was cancelled. Sara remains paid at zero. Six open debts and four customers with a balance.
- Drawer #3 is OPEN. Starting 30000.00, one cash sale +4000.00, one refund/cash out −4000.00, cash in 0.00, debt collections 0.00, expected 30000.00. Drawer #2 CLOSED, starting 30000.00, expected and counted 30250.25, difference 0.00. Drawer #1 CLOSED, starting 50000.00, expected 77500.50, counted 76500.50, difference −1000.00. Closed-session figures are carried forward from the debts handoff.
- Both active users' carts were seen empty. Disabled users inherited empty carts. Settings remained متجر صفقة, Arabic RTL, SYP, auto-print OFF. No settings changes.
- PDFs in %LOCALAPPDATA%\Temp\safqa-cu\prints: history-reports-receipt-4.pdf and history-reports-today.pdf. The receipt only printed its header. The report is the final Today report after both cancellations.
- End state matches the plan with the permitted added sale #20. No other sales, drawer movements or debt changes were made by this tester.

