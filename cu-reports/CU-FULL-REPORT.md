# Safqa: full computer-use test report

- Date: 2026-11-23
- Testers: 8 Codex agents (GPT-6.2 Sol, medium), driving the real app window by computer use, one after another on one shared test shop. No code was changed.
- Test shop: `%LOCALAPPDATA%\Temp\safqa-cu\shop`. The real old shop data was never touched.
- Detailed reports: [CU-auth](CU-auth.md), [CU-products](CU-products.md), [CU-selling](CU-selling.md), [CU-drawer](CU-drawer.md), [CU-debts](CU-debts.md), [CU-history-reports](CU-history-reports.md), [CU-settings-backup](CU-settings-backup.md), [CU-ux-language](CU-ux-language.md).

## Verdict

**The app works, and it keeps data safe, but it cannot yet be trusted with money or paper.**

- Data safety is strong. Double clicks, force-kills, restores and a damaged database never lost or doubled a sale.
- Two bugs make the money wrong: short cash counts as fully paid, and the Reports chart counts unpaid debt as cash.
- Every printout has a problem. The worst is the receipt reprint, which prints only the header.
- On a smaller till screen, the total and the Pay button scroll out of sight.
- The Arabic app still shows English in many places, and many warnings come after the action instead of before it.

## 1. Scorecard

| # | Category | PASS | FAIL | PARTIAL | In one line |
|---|---|---:|---:|---:|---|
| 1 | auth | 14 | 2 | 1 | Setup, login and staff work; English leaks into Arabic. |
| 2 | products | 9 | 1 | 0 | Catalogue works; duplicate names reach the till. |
| 3 | selling | 11 | 4 | 0 | Selling works; short cash is accepted; receipts are poor. |
| 4 | drawer | 6 | 1 | 1 | Close-out maths is right; warnings come too late. |
| 5 | debts | 3 | 3 | 1 | Balances right to the cent; roles and screens have gaps. |
| 6 | history-reports | 4 | 5 | 0 | Cancelling is right; Reports and reprints are wrong. |
| 7 | settings-backup | 8 | 1 | 0 | Backup, restore and recovery all brought the data back. |
| 8 | ux-language | 3 | 6 | 1 | Usable by keyboard; small windows hide Pay; English leaks. |
| | **Total** | **58** | **23** | **4** | |

## 2. What is wrong, by severity

### Critical: the money is wrong

1. **Short cash is saved as fully paid.** (selling S4, drawer D2, ux U5)
   - A 4,000.00 sale paid with 3,999.99 saves as paid in full, with no warning.
   - The drawer then expects 0.01 more than is in it. This happened twice (#2 and #10).
   - Checkout keeps "paid" at the full total, even when less cash is typed.
   - Three testers found it on their own.
2. **The Reports payment chart counts unpaid debt as cash.** (history-reports H4, ux U7)
   - It showed cash 47,500.00. The real cash was 29,250.25. The 18,249.75 difference is unpaid debt.
   - Pay-later sales are shown as "Cash" or "Other". The owner believes money came in that never did.

### Major

**Receipts and printing**

3. The receipt reprint prints only the shop name, order number and column headings. The items, totals and payment are missing. (H2)
4. Change is missing from the receipt. Checkout shows 1,000.01 change, but the receipt does not. (S8, H2)
5. Auto-print stops the checkout with a Windows print dialog in English that needs a click. (S15)
6. The debt statement for 4 entries prints on 2 pages, mostly blank, with English labels and UTC times. (De5)

**Wrong or misleading records**

7. Two products can share a name and appear at the till with different prices. (P3)
8. Cashiers can add manual debts. The spec says only the owner can. (De4)
9. A customer's open history shows an old balance after a payment, until it is selected again. (De2)
10. Reports does not show how much debt was collected. (H4)
11. The Payments screen labels debt collections as "Sale", and calls money received "revenue". (H7)
    - Its total (57,511.00) still includes the 4,000.00 of cancelled sale #20, while Reports says 53,511.00. Two screens, two "takings" numbers. (U7)
12. History search cannot find a sale by customer name. (H1)
13. Changing the currency silently relabels every old sale and receipt (SYP becomes USD, same numbers), with no warning. (B1)

**Warnings that come too late**

14. Taking cash with the drawer closed saves the sale first, then warns that the cash is outside the drawer. A green success and a yellow warning show together. (S1, D5, De7)

**Till screen and drawer**

15. On a smaller till screen, the total and the Pay button scroll out of sight. (U3)
    - At 1024×768 they are hidden even with one item.
    - At half-screen, a four-item cart hides Save sale.
16. Closing the drawer fills "counted cash" with the expected amount and shows "no difference". A busy cashier can confirm without counting. (D3, U6)

### Minor

**Printing layout** (each printout)
- A one-item receipt splits over 2 pages, with a big blank area at the top. (S15)
- The drawer close-out has a blank second page, English labels, and staff shown as numbers ("2") instead of names. (D4)
- The report prints tiny, against the right edge (Arabic partly cut), with a blank second page. (H6)

**English left in the Arabic app**
- The audit log shows raw keys: "update", "user #4", "is_active: false". (A13)
- The short-password message is the browser's English text. (A5)
- A new English shop gets the Arabic receipt footer "شكراً لكم". (A16)
- "Debt payment" and "Cancel sale #20" are in English in the Register. (De, H3)
- Reports shows raw keys "today", "this_week", "this_month"; the date pickers are English. (H)
- The top bar shows role codes "user" and "admin" in English. (A)

**Forms and messages**
- An empty login says "wrong username or password" instead of "fill in the fields". (A3)
- A price that is too big gets the message "enter a positive price with two decimals". (P3)
- The red delete button on the last size does nothing and says nothing. (P5)
- Date ranges show generic red errors while typing, and a reversed range doesn't say what is wrong. (H)
- Recovery says "a restore or import was interrupted" when the database was simply damaged. (B7)
- First-open restore and recovery show the backup date as "Unknown". (B6, B7)
- Empty screens in a new shop blame a filter: Selling says "No matching results", and History and Payments say the same. (U6)
- The cancel-sale prompt doesn't say which customer's debt is cleared or how much cash to hand back. (H3, U6)
- Dates are written differently in tables, the header and receipts. Typed numbers are plain Western digits, while totals are formatted. (U7)

**Small workflow gaps**
- Enter in "cash received" does not confirm the sale. (S12, U4)
- Signing out with items in the cart has no prompt. (U6)
- Closing the window during payment drops the cash typed, without a warning. (B9)
- Settings puts Save, Back up and Restore below the fold. (U3)
- Small targets: cart-line +/− and X, category arrows, and close-together row buttons are hard to hit, even with a mouse. (U9)
- Long product names are cut off on the selling cards. (P3)
- Categories past the first few are hidden behind a small arrow. (P10)
- The debt table cannot be sorted. (De1)
- "أحمد" and "احمد" become two customers, without a prompt. (De6)
- A cashier's empty Products screen says "add your first product", but they have no Add button. (A7)

## 3. Where a user will feel lost or disgusted

1. **"Did the money really come in?"** This is the biggest trust problem.
   - Checkout shows "paid" at full when less cash was given.
   - History calls an unpaid sale "Cash".
   - Payments calls a debt collection "Sale".
   - The report chart calls debt "cash".
   - An owner who checks the numbers will stop trusting the app.
2. **Printing in front of a customer.**
   - Every print opens an English Windows dialog in the middle of an Arabic sale.
   - Paper comes out with blank sheets, tiny text at the edge, or (on reprint) no items at all.
   - This is the most embarrassing moment at the till.
3. **Told after it's too late.**
   - The closed-drawer warning, and the cash-outside-drawer warning, come after the money is saved.
   - Clear cart and disabling a user happen in one click, with no undo.
4. **Half Arabic.**
   - English shows up in the audit log, the Register, Reports, print-outs, dates, roles, browser messages and file dialogs.
   - It feels unfinished to an Arabic-speaking owner.
5. **Finding things.**
   - The sidebar is icons only at first; Register and Payments look alike.
   - F5 drops you back to Selling.
   - A customer's history opens below the table, without scrolling to it.
6. **Messages far from the problem.**
   - Toasts appear at the bottom-left, stack up, and disappear.
   - Dialogs jump when an error appears, so the next click misses.
7. **Too many steps to sell.**
   - Save Sale, then Confirm, even for a card payment.
   - The customer field only appears after the paid amount is typed.
8. **Fear during restore and recovery.**
   - The backup date shows "Unknown", and the file name gives no clue.
   - Nothing shows which shop or how many sales the backup holds.
   - Recovery blames a restore nobody started, and doesn't offer the daily copy.
   - After restore, there is no "done" message, just the login screen.
9. **Free-text customers.**
   - The same person can become two customers, and History search can't find them by name.
10. **A new cashier's first sale** (the ux tester's story, U10):
    - The product cards are easy to spot, but Water opens a second picker with tiny +/− buttons.
    - On a smaller screen, they see the item in the cart but have to scroll to find the total and Save sale.
    - "Save sale" sounds final, but opens another step with three numbers (Amount paid, Cash received, Change) to read before knowing where to type.
    - Enter does nothing; Tab goes through Note and Cancel before Confirm.
    - To find the drawer afterwards, they hover over unnamed icons.

## 4. What works well (keep it)

- **Data safety:**
  - A double click made one sale.
  - A force-kill right after Pay left exactly one sale.
  - The cart survived restarts and force-kills.
  - Backup, restore, first-open restore and recovery each brought back exactly 18 sales / 67,500.00 / debts 62,989.50 / drawer 30,000.00.
  - The daily automatic copy exists.
- **The maths outside the two critical bugs:**
  - Drawer close-out (77,500.50 expected, −1,000.00 short) was right.
  - Debts reconciled to the cent.
  - Cancellations refunded the drawer and cleared the debt correctly.
  - Top items matched.
- **Roles:** the forced password change, disabled users locked out, the last owner protected, and cashiers kept out of product editing.
- **Products:** multi-size products in one Save, Arabic and English search, and price ranges on cards.
- **Setup:** three clear first-open choices, and a detailed old-shop import preview.
- **Look and feel:** Arabic and English both mirror correctly, money keeps separators and two decimals, focus rings are clear, screens are fast, and a full cash sale can be done by keyboard only.

## 5. Not tested

- The final old-shop import: it needs the real old owner's login. The owner must do this step.
- A real receipt printer: only "Microsoft Print to PDF" was used.
- Two people signed in at the same time.
- A real touch screen.

## 6. Suggested fix order

1. Refuse short cash at checkout (Critical 1).
2. Fix the Reports payment split: cash, card and pay later as they really are (Critical 2). Add debt collected.
3. Build native printing from Rust (already planned). It replaces the WebView print path behind items 3–6 and all printing-layout items, so fix them there, not in the old path.
4. Keep the total and Pay button always visible on the till screen, at any window size.
5. Show the drawer-closed warning before cash is taken. Leave "counted cash" empty at close.
6. Make manual debts owner-only, and refresh the customer history after a payment.
7. Label payments as sale or debt collection everywhere (History, Payments, Reports), and make Payments and Reports agree on takings.
8. Sweep every leftover English string in Arabic mode.
9. Warn on duplicate product names and similar customer names.
10. Fix the recovery message and show backup dates in every restore screen.
11. Then the small workflow gaps (Enter to confirm, sign-out prompt, empty-state wording, and the rest).
