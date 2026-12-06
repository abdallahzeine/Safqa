# CU-debts

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS. Payments and drawer cash reconciled to the cent. The cashier could create manual debt, the selected history showed stale balances, and a four-entry statement spilled across two pages.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| De1 | List, credit sales, search and sort | Match earlier balances, add محمد and Ahmad, and try lookup and ordering | Opened with أحمد 2749.75, Sara 2749.75 and اختبار الصندوق 4000.00, total 9499.50. Saved and verified #16 محمد and #17 Ahmad for 2500.00 each. Searching `sara` isolated the Sara row, while summary and selected history stayed global. Customer chips were ordered by descending balance, but clicking the table balance heading with multiple rows did nothing. No manual sort control was visible. | PARTIAL |
| De2 | Customer history | Show credit purchases, payments and current balance | Initially أحمد showed sale #6 for 4000.00 and cash payment 1250.25, leaving 2749.75. After creating and paying debts, the selected history kept showing 2749.75 and only the old entries while the customer chip showed 2500.50. Reselecting the customer retrieved current entries. | FAIL |
| De3 | Receive cash and card and validate amounts | Refuse invalid and excessive amounts, clear Sara with exact payment, and attribute cash | Letters, zero and −1 disabled recording with an Arabic amount hint. 2750.00 on 2749.75 was blocked with a balance-specific message. Pay All filled 2749.75. Sara card payment left 0.00 and marked paid. أحمد cash 250.25 left 2499.50 on #6. Register reconciled 30000.00 + 250.25 = 30250.25. | PASS |
| De4 | Manual debt and roles | Owner creates, edits and deletes test debt. Cashier views and collects. | Owner added 50000.00 for أحمد, edited it to 49000.50 and deleted the separate 1.00 test debt. Cashier could see debts and take both cash and card, had no Edit/Delete buttons, and could create and save the 1.00 manual debt. Cashier also saw the statement button. | FAIL |
| De5 | Print أحمد statement | Usable statement with clear Arabic and correct totals | Microsoft Print to PDF saved the statement. Both pages rendered, with no visible clipped rows. Almost all of page 1 was blank before a tiny bilingual block at bottom left. Page 2 started with payments. Key labels were English and print showed UTC. Amounts matched: 53000.50 debt less 1500.50 paid = 51500.00 outstanding. | FAIL |
| De6 | Compare spelling variants | Observe whether similar names share a balance | #18 احمد remained separate from أحمد, 2500.00 versus 51500.00. #19 entered as lowercase `ahmad ` appeared as `ahmad` in the table, but grouped under Ahmad with #17 for 5000.00. Free-text checkout gave no prompt about similar Arabic spellings. | PASS |
| De7 | Cash with drawer closed and reopen | Clear warning that cash is outside the drawer, then open at 30000.00 | Closed #2 at expected and counted 30250.25. Cash payment 10.50 on #15 left 3989.50. A yellow Arabic toast explicitly said the payment was saved but no cash was added to a drawer. It appeared after saving. Opened #3 at 30000.00 and verified that expected cash stayed at 30000.00 after the credit sales. | PASS |

## 2. Bugs

### Cashier can create manual debt
- Severity: Major.
- Screen: Debts as cashier.
- Steps to repeat: Add Debt → enter أحمد and 1.00 → Save.
- Expected / Actual: Manual additions should be owner-only. Cashier saved a new row and increased the balance by 1.00. Owner removed this row during the test.

### Selected customer history shows a stale balance
- Severity: Major.
- Screen: Debts → customer history.
- Steps to repeat: Select أحمد, add a debt or record a payment through View, then return to the list.
- Expected / Actual: The open history should show the new ledger and balance. The selected history still showed 2749.75 while the customer chip showed 2500.50. Selecting the customer afresh updated the history.

### Short statement prints on two sheets
- Severity: Major.
- Screen: Debts → أحمد → كشف حساب.
- Steps to repeat: Print to Microsoft Print to PDF using the default portrait settings and open the output.
- Expected / Actual: Four entries should be easy to read together. The tiny statement starts near the bottom left of page 1 and continues with payments at the top of page 2. Important labels such as Outstanding and Cash are in English in the Arabic shop, and timestamps show UTC.

## 3. Where a user feels lost or annoyed

- Checkout accepted احمد as a separate customer from أحمد without a prompt. A worker can quote the wrong balance or collect against the wrong account.
- The table has no visible manual sorting controls. The balance heading does nothing. Search changes the table only, while a different customer's history and shop totals can still be on screen.
- Selecting a customer adds their history below the table with no automatic scroll. With four debt rows the owner had to scroll to find the statement.
- A new debt with no payments says no payments match the selected filter. The empty state suggests there may be hidden payments.
- The closed-drawer warning arrives after payment has already been saved. Staff learn where the cash went only after committing.
- Register showed the Arabic debt movement with the English description “Debt payment أحمد”.

## 4. Good things worth keeping

Pay All used the exact cents and the card payment independently marked Sara paid. The overpayment hint identified the specific problem. The customer summary grouped the Latin spellings despite case and the trailing space. Register displayed the actual debt cash movement and closed with a zero discrepancy.

## 5. Not tested, and why

The cashier's statement button was observed. Actual PDF generation was tested using the owner as specified for De5. De6 uses one Water Bottle, the least expensive active item at 2500.00. De1 to De7 were all exercised.

## Hand tally

All amounts are SYP. The starting 9499.50 was أحمد 2749.75 from #6 (4000.00 less 1250.25 cash to drawer #1), Sara 2749.75 from #7, and اختبار الصندوق 4000.00 from #15.

| Action | Customer | Amount | Method | Balance after | Cash drawer |
| --- | --- | ---: | --- | ---: | --- |
| Cashier created disposable manual debt | أحمد | +1.00 | Manual | 2750.75 aggregate | None |
| Cashier paid sale debt #7 | Sara | −2749.75 | Card | 0.00 | None |
| Cashier collected on sale debt #6 | أحمد | −250.25 | Cash | 2499.50 on #6, 2500.50 aggregate | #2, expected 30250.25 |
| Owner deleted disposable manual debt | أحمد | −1.00 | Manual | 2499.50 aggregate | None |
| Owner added manual debt | أحمد | +50000.00 | Manual | 52499.50 aggregate | None |
| Owner edited manual debt to 49000.50 | أحمد | −999.50 | Manual | 51500.00 aggregate | None |
| Owner collected on sale debt #15 | اختبار الصندوق | −10.50 | Cash | 3989.50 | No drawer open |
| Owner sold one Water Bottle, #16 | محمد | +2500.00 | Pay later | 2500.00 | No cash |
| Owner sold one Water Bottle, #17 | Ahmad | +2500.00 | Pay later | 2500.00 | No cash |
| Owner sold one Water Bottle, #18 | احمد | +2500.00 | Pay later | 2500.00 | No cash |
| Owner sold one Water Bottle, #19 | ahmad | +2500.00 | Pay later | 5000.00 grouped under Ahmad | No cash |

Invalid payment attempts moved zero. New payments total 3010.50 (card 2749.75, cash in #2 250.25, cash outside any drawer 10.50). With the earlier 1250.25 in #1, payments since the shop opened total 4260.75. The 49000.50 manual debt has no sale or payment attached.

## 6. Handoff to the next tester

- Shared shop: %LOCALAPPDATA%\Temp\safqa-cu\shop. Closed Safqa with the window X and verified the window was gone.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both signed in. temp1 / tempfinal123 / cashier (User) / off and owner2 / owner2345 / owner (Admin) / off, inherited.
- Six active products: أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- 19 sales, #1–#19, gross 70000.00. #16–#19 are four full-debt Water Bottle sales by owner, 2500.00 each with 0.00 paid at checkout. No cancellations. Use the preceding selling and drawer tallies for #1–#15.
- Verified all balances: أحمد 51500.00 (2499.50 on #6 and 49000.50 manual), Ahmad 5000.00 (#17 and #19, 2500.00 each), اختبار الصندوق 3989.50 (#15), احمد 2500.00 (#18), محمد 2500.00 (#16), Sara 0.00 and paid (#7). Five customers with open balances across seven open debts, total 65489.50. The disposable 1.00 debt is gone.
- Drawer #3 OPEN. Starting 30000.00, expected 30000.00, no cash movement. Drawer #2 CLOSED. Starting 30000.00, cash debt payments 250.25, expected and counted 30250.25, difference 0.00. Drawer #1 CLOSED, starting 50000.00, expected 77500.50, counted 76500.50, difference −1000.00. The 10.50 on #15 was collected after #2 closed and before #3 opened.
- Cashier cart was empty on entry and that role made no sales in this category. Owner cart verified empty after #19. Disabled users inherited empty carts.
- Settings remain متجر صفقة, Arabic RTL, SYP, auto-print OFF. No settings edits.
- Printed statement: %LOCALAPPDATA%\Temp\safqa-cu\prints\debts-ahmad.pdf. It predates the four spelling-check credit sales. Reselect a customer after a debt write before reading their statement.
- End state matches the plan: drawer open, Sara paid, other debts present and carts empty.
