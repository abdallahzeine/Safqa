# CU-selling

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS. 11 PASS, 4 FAIL. Cash checkout can record more than the customer tendered.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| S1 | Cash before opening, then open | Explain closed-drawer handling, then open with 50000.00 | Saved Soap as #1 at 4000.00, then warned in Arabic that the cash was outside any drawer. Warning arrived after confirmation. Opened drawer #1 with 50000.00, expected 50000.00 and zero cash sales. | PASS |
| S2 | Cart arithmetic and controls | Sizes, quantity changes, remove and Clear | Selected small tea, raised it to four, reduced to three, and verified 7500.50 × 3 = 22501.50. Line X removed it. Clear emptied the 999-item cart in S14. | PASS |
| S3 | Search | Match Arabic and English names | شاي returned only tea. Lowercase water returned only Water. | PASS |
| S4 | Cash | Refuse short cash, accept exact cash and calculate change | 3999.99 was accepted for Soap at 4000.00 as order #2, recorded fully paid with zero change. Exact 4000.00 saved as #3. For #4, 5000.01 − 4000.00 = 1000.01, correctly shown in checkout. | FAIL |
| S5 | Card | Record full payment as card | #5 recorded 4000.00 as card. Selecting Card still requires Save and Confirm. | PASS |
| S6 | Pay later | Require customer name and save debt | Confirm disabled until أحمد was entered. #6 paid 0.00, Debts showed 4000.00. | PASS |
| S7 | Partial payment | Debt equals remainder | #7 cash 1250.25, 4000.00 − 1250.25 = 2749.75, matched Debts for Sara. Both balances totaled 6749.75. | PASS |
| S8 | Receipt and print | Shop, items, total, paid, change and sequence | #4 showed متجر صفقة, Soap (Bar) × 1, 4000.00 total and paid, order #4, but omitted 1000.01 change. Print preview showed readable Arabic, no visible clipping and a large blank area above the right-aligned receipt. Microsoft Print to PDF was available. Cancelled to honor the report-only write restriction. | FAIL |
| S9 | Cart persistence | Survive navigation, restart, and account switch | One Soap at 4000.00 survived Register and back, normal X close and restart, and switching to the owner and back. Owner cart was empty. | PASS |
| S10 | Rapid confirmation | Exactly one sale | Double-clicked Confirm for #4. History showed exactly seven orders after seven intended sales, including one #4. | PASS |
| S11 | Forced stop after Confirm | Zero or one new sale after restart | Confirmed a 4000.00 card sale, then immediately issued Stop-Process -Name Safqa -Force in the next tool call. After reopening, History showed exactly 9 sales total, up from 8, with one new order #9. The cashier cart was empty. No pending or previously saved message was visible. | PASS |
| S12 | Keyboard | Type quantity, confirm with Enter, dismiss with Esc | Typed 999 and pressed Enter in the quantity field. Esc closed the size picker. Enter in the cash received field did not confirm payment. | FAIL |
| S13 | Empty cart | Pay is disabled or explained | Empty cart showed a disabled Save Sale. Clicking did not open payment. | PASS |
| S14 | Large quantity | Exact total, usable layout, clears without paying | 999 × 4000.00 = 3996000.00. Quantity, line price, totals and Save fit. Clear removed it with no sale. | PASS |
| S15 | Auto-print | Print once automatically, restore off | Owner saved #8 by card. One print dialog opened automatically, requiring a manual Print click. One-item receipt preview spans two sheets, with the footer on sheet two. Cancelled the preview and saved the setting off. Verified off after restart. | FAIL |

## HAND TALLY

| Order | Seller | Method | Total | Paid now | Debt | Customer |
| --- | --- | --- | ---: | ---: | ---: | --- |
| 1 | cashier | Cash, outside drawer | 4000.00 | 4000.00 | 0.00 | — |
| 2 | cashier | Cash | 4000.00 | 4000.00 recorded, 3999.99 entered | 0.00 | — |
| 3 | cashier | Cash | 4000.00 | 4000.00 | 0.00 | — |
| 4 | cashier | Cash | 4000.00 | 4000.00 net, 5000.01 tendered | 0.00 | — |
| 5 | cashier | Card | 4000.00 | 4000.00 | 0.00 | — |
| 6 | cashier | Pay later | 4000.00 | 0.00 | 4000.00 | أحمد |
| 7 | cashier | Part, cash | 4000.00 | 1250.25 | 2749.75 | Sara |
| 8 | owner | Card | 4000.00 | 4000.00 | 0.00 | — |
| 9 | cashier | Card | 4000.00 | 4000.00 | 0.00 | — |

All nine orders were for one Soap (Bar). Gross 36000.00 = 17250.25 recorded cash + 12000.00 card + 6749.75 debt. Of the recorded cash, 4000.00 from #1 was outside drawer #1. Orders #2, #3, #4 and #7 account for its recorded cash sales of 13250.25. The expected register balance is 50000.00 + 13250.25 = 63250.25. If counted from the amounts actually entered and the change shown, the drawer would have 63250.24 because #2 was short by 0.01.

## 2. Bugs

### Short cash saves as paid in full
- Severity: Critical.
- Screen: Selling → Save Sale → Cash.
- Steps: Add one Soap at 4000.00. Enter 3999.99 in Cash received, then confirm.
- Expected / Actual: Refuse and explain the shortage. Confirm stayed active, change showed 0.00, and #2 recorded 4000.00 paid. The drawer used 4000.00 for this sale.

### Change disappears from the receipt
- Severity: Major.
- Screen: Selling → Last sale receipt and manual print preview.
- Steps: Pay 5000.01 cash for 4000.00 and confirm.
- Expected / Actual: The receipt shows 1000.01 change. Checkout showed it correctly, but the receipt and print preview only showed 4000.00 total and paid, with no tender or change.

### Auto-print stops the checkout for a manual click
- Severity: Major.
- Screen: Settings → Automatic printing after sale, then Selling.
- Steps: Enable, save, and confirm a one-item card sale as owner.
- Expected / Actual: Start printing once without cashier input. One blocking English print dialog opened with one copy selected and required Print or Cancel. No second dialog appeared after Cancel.

### Auto-print splits one short receipt over two pages
- Severity: Minor.
- Screen: Automatic print preview for #8.
- Steps: After confirming one Soap on card, inspect the automatic preview and scroll to the page break.
- Expected / Actual: Fit the receipt on one sheet. Large blank space preceded the receipt, which sat at the bottom right of sheet one. The footer spilled to sheet two.

### Enter in Cash received does not confirm
- Severity: Minor.
- Screen: Selling → Cash checkout.
- Steps: Enter exactly 4000.00 in Cash received and press Enter while the field has focus.
- Expected / Actual: Confirm the sale. The dialog stayed open until Confirm was clicked. Quantity entry and Escape in the size picker worked.

## 3. Where a user feels lost or annoyed

- Selling: Cash before opening the drawer looks like a normal sale until it saves. The worker sees a green success and a yellow warning together at the bottom left, after the chance to open the drawer for that sale has passed.
- Selling: Save Sale opens another screen and then offers Confirm Sale. Card requires the same extra confirmation despite the simple one-tap flow in the shop description.
- Checkout: Paid amount, cash received and change are three different displays. The paid amount starts at the full total even if the cashier enters less cash. There is no shortfall signal before save.
- Partial payment: The customer field appears only once a valid paid amount is typed. The dialog recenters and shifts the amount field at that moment, which makes the next click easy to miss.
- Receipt: At the 1282×832 window size, Print was below the fold and the success toast briefly covered part of the receipt. The English print controls interrupt the Arabic checkout.
- History: The full-debt sale shows Cash in the method column and Debt in the status column even though it brought in 0.00. A quick scan of method alone can mislead.
- Cart: The line removal control is a small X. Clear empties the entire cart in one click, with no confirmation or undo visible.
- Restart: The cashier saw an empty selling screen after the forced stop. History was the way to establish that the last sale had saved.

## 4. Good things worth keeping

- Arabic and English search worked. The size picker kept the half-pound decimal, and totals responded to quantity edits.
- Exact cash and change arithmetic matched the tender on successful exact and overpaid checkouts. Full and partial debt matched the Debts screen to 0.01.
- The cashier could resume the same cart after reopening. The owner saw a separate cart, and repeated confirmation produced one order.
- History identified the cashier and owner on their respective sales. The register excluded the cash sale made before opening.

## 5. Not tested, and why

- Manual and automatic print previews were inspected. I cancelled without writing a PDF because this assignment allowed only the report file to be created. Physical printing was unavailable.
- S11 used separate click and PowerShell calls. No duplicate was observed, but the delay was unmeasured and the test does not establish where the force-stop landed within the save operation.

## 6. Handoff to the next tester

- Shared shop: %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa is closed with the window X.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both signed in successfully.
- temp1 / tempfinal123 / cashier (User) / off. owner2 / owner2345 / owner (Admin) / off. Inherited from auth.
- Six active products in SYP. أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- History shows 9 sales, orders #1–#9, gross 36000.00. After S11 there were exactly 9 sales, one more than before the forced stop. No cancellations. See HAND TALLY for reconciliation.
- Open debts: أحمد 4000.00 from #6 and Sara 2749.75 from #7. Total 6749.75. No debt collections.
- Drawer #1 is OPEN. Starting cash 50000.00. Register verified four cash sales totaling 13250.25, no cash in, no cash out, no debt collections, expected 63250.25. Exclude #1 from the drawer. The 0.01 shortfall on #2 is already part of the selling result and separate from drawer test actions.
- Both active users’ carts are empty. The disabled accounts inherited empty carts. متجر صفقة, Arabic RTL, SYP. Auto-print was restored OFF and verified after restart.
- The planned selling end state is in place.

