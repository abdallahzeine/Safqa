# Safqa hands-on test with computer use

Safqa is a simple offline till (POS) for one small shop on one Windows PC. It has two kinds of people: the **owner**, who can do everything, and the **cashier**, who sells and takes payments. Money is in SYP with two decimals. The default language is Arabic (right to left), and English is the other choice.

What the app is supposed to do is written in plain language in `docs/level-understanding.md`. Read it before you start. It is the yardstick for PASS and FAIL.

## How the testing is organised

- There is **one shop** that lives through the whole test, like a real shop's first days.
- Testers run **one after another**, and each continues from where the previous one stopped:
  1. `auth` creates the shop and the people.
  2. `products` fills the shelves.
  3. `selling` is the cashier's first selling day.
  4. And so on, down the list below.
- Each tester reads **all earlier reports** first, especially their **Handoff** section, then tests their own category and writes `cu-reports/CU-<category>.md`.
- **Only test.** Do not change code or any project file except your own report. Do not build and do not commit.

---

## Common rules (every tester)

### 1. Computer use
- First, take a screenshot and make sure you can click and type on this PC.
- If you cannot, write your report file with one line, `BLOCKED: no computer use available`, and stop.

### 2. The app
- The app file is `C:\Users\abdallah\Desktop\Safqa\frontend\src-tauri\target\x86_64-pc-windows-msvc\debug\Safqa.exe`. It is a test build with the screens built in.
- Start it from PowerShell on **the shop folder**. Always close any running Safqa first.
  ```powershell
  Get-Process Safqa -ErrorAction SilentlyContinue | Stop-Process -Force
  $env:SAFQA_DATA_DIR = "$env:LOCALAPPDATA\Temp\safqa-cu\shop"
  Start-Process "C:\Users\abdallah\Desktop\Safqa\frontend\src-tauri\target\x86_64-pc-windows-msvc\debug\Safqa.exe"
  ```
- `SAFQA_DATA_DIR` must always be set. Without it the app opens the owner's own test shop, which you must not touch.
- **Normal close:** the window's X button.
- **Crash:** `Stop-Process -Name Safqa -Force`.
- **When you finish,** close the app so the next tester starts clean.

### 3. Data
- All test data lives under `%LOCALAPPDATA%\Temp\safqa-cu\`:
  - `shop\` is **the** shop that carries through all testers. Keep it healthy for the next tester.
  - Side tests that need an empty or throwaway shop use their own new folder `side-<name>\`, and you start the app with `SAFQA_DATA_DIR` set to that folder.
  - `legacy-copy\legacy-original.sqlite3` is a copy of the old shop's database. It is for the import check only.
  - `backups\` is where backups go. Create it if missing.
- **Never** open, change or delete anything in these two folders:
  - `%LOCALAPPDATA%\Safqa-development\`, which holds the only copy of the real shop data
  - `%LOCALAPPDATA%\com.safqa.pos\`, the owner's own test shop

### 4. The shop's fixed facts (the auth tester creates them; everyone else relies on them)
- **Shop:** "متجر صفقة", language Arabic, currency SYP.
- **Owner:** `owner` / `owner1234`.
- **Cashier:** `cashier`, created with the first password `cashier1234`.
  - At their first login the password is changed to `cashier5678`.
  - From then on, log in as `cashier` / `cashier5678`.
- If any tester has to change one of these, they must say so in their Handoff.

### 5. Printing and file dialogs
- There is no receipt printer. When Print opens the Windows print dialog:
  - If "Microsoft Print to PDF" is listed, print to `...\safqa-cu\prints\<category>-<name>.pdf` and look at the PDF: layout, Arabic, cut-off text.
  - Otherwise cancel, and note what happened.
- Backup, restore and import open the Windows file dialog. Type the full path into the file-name box.

### 6. How to look
- Behave like a real shop worker who is busy, not technical, and sometimes in a hurry.
- Check every money number by hand: totals, change, drawer, debts and reports.
- Besides PASS and FAIL, write down every moment where a worker would feel **lost**, such as not knowing where to click, what a message means or whether something worked.
- Also write down every moment where a worker would feel **annoyed or put off**:
  - too many steps
  - an ugly or broken layout
  - a scary or technical message
  - slowness
  - text in the wrong language
  - no feedback after an action
- If the app crashes or freezes, write down the exact steps, start it again and carry on.
- Write your report **as you go**. Update the file after every few checks so nothing is lost if you are stopped.

---

## Report format: `cu-reports/CU-<category>.md`

```markdown
# CU-<category>

- Tester / date
- Overall: WORKS | WORKS WITH PROBLEMS | BROKEN (one line why)

## 1. Results
| ID | Check | Expected | What happened | Result |
(Result is PASS, FAIL, PARTIAL or SKIPPED with a reason)

## 2. Bugs
### <short title>
- Severity:
  - Critical: wrong money, lost data or a crash
  - Major: a feature is broken or a task is blocked
  - Minor: it works but a detail is wrong
  - Cosmetic
- Screen:
- Steps to repeat:
- Expected / Actual:

## 3. Where a user feels lost or annoyed
- <screen>: <what happens>, then why it hurts, then how a shop worker would react

## 4. Good things worth keeping
## 5. Not tested, and why

## 6. Handoff to the next tester
- The current logins (user / password / role / active or off)
- What the shop holds now (products, sales, debts, drawer open or closed and its starting cash, open carts)
- Settings changed from the defaults
- Anything odd the next tester must know
```

---

## Categories, in run order

### 1. `auth`: first open, creating the shop, sign in and staff
**Main shop.** The folder `shop\` does not exist yet. Create it empty and start the app on it.

- **A1** First launch.
  - Which screen appears, and are the three choices clear (new shop / bring in old data / restore a backup)?
  - Language and direction on the very first screen.
- **A2** New shop form. Try each of these and judge the error messages:
  - empty fields
  - a password under 8 characters
  - a missing shop name

  Then create the shop with **the fixed facts** (section 4).
  - Where does the app land?
- **A3** Login:
  - wrong password, unknown user, empty fields (judge the messages)
  - then the owner logs in (the spec says it lands on the selling screen)
- **A4** Close and reopen. It must show the login screen, not setup again.
- **A5** The owner adds users:
  - `cashier` / `cashier1234`, cashier role
  - `temp1` / `temp12345`, cashier role
  - `owner2` / `owner2345`, owner role
  - also try a duplicate name and a short password
- **A6** The cashier's first login.
  - It must force a new password.
  - Try a short one, then a mismatch if there is a confirm box, then `cashier5678`.
- **A7** As the cashier, try every menu item.
  - The cashier must **not** be able to:
    - edit products
    - manage users
    - change settings or back up
    - cancel sales
  - Write down exactly what the cashier sees and can do.
- **A8** Logout, and switching between people.
- **A9** Reset `temp1`'s password. At their next login they must choose a new one.
- **A10** Turn off `temp1`. They must not be able to log in.
- **A11** The owner changes their own password, then changes it back to `owner1234`.
- **A12** Try to turn off or demote the last active owner. Use `owner2`: turn `owner2` off first, then try it on `owner`. It should be refused with a clear reason. Leave `owner2` off at the end.
- **A13** The log of important actions on the Users page: is it understandable?
- **A14** Reload the window (F5 / Ctrl+R) while logged in, then close and reopen the app. What happens each time? Is it acceptable for a shop?
- **A15** Start the app twice in a row. Only one window should exist.
- **Side tests** (each in a new empty `side-…` folder, never `shop\`):
  - **A16** `side-english`: set up a shop in **English**. The whole app must be English, left to right.
  - **A17** `side-import`: bring in old data.
    - Cancel the file dialog: you should come back calmly, with no error.
    - Pick a small `.txt` you create: you should see a clear error.
    - Pick `legacy-copy\legacy-original.sqlite3`.
      - Read the summary. Are the counts and words clear?
      - Type a wrong owner name or password: you should see a clear error and be able to try again.
      - Then cancel: you should be back at the three choices.
    - The real old owner password is unknown, so mark the final import as SKIPPED.
- **End state:**
  - The `shop\` folder has the owner, `cashier` (`cashier5678`), `temp1` turned off and `owner2` turned off.
  - There are no products and no sales.

### 2. `products`: filling the shelves
**Main shop.**

- **P1** As the owner, add these products. One Save must save each product with all its sizes:

  | Product | Category | Sizes and prices |
  |---|---|---|
  | أرز | مواد غذائية | 1 كغ 12000.00, 5 كغ 55000.00 |
  | سكر | مواد غذائية | 1 كغ 9500.00 |
  | شاي | مشروبات | صغير 7500.50, كبير 14000.00 |
  | Water | Drinks | Bottle 2500.00, Pack of 6 13500.00 |
  | Soap | Cleaning | Bar 4000.00 |
  | زيت زيتون | مواد غذائية | 1 لتر 85000.00 |

- **P2** The products list. Search with Arabic and with English names.
- **P3** Bad input on a throwaway product. Judge each message:
  - an empty name
  - no sizes
  - a price that is empty, `0`, negative, letters, `1.234`, or `99999999999`
  - a very long name
  - a duplicate product name
- **P4** Edit: change شاي كبير to 15000.00 and save. Check that the selling screen shows the new price.
- **P5** Make a product `تجربة` with two sizes.
  - Remove its first size: does the product's shown price change sensibly?
  - Remove its last size: what happens to the product?
  - Then delete or switch off `تجربة`.
- **P6** Switch Soap off: it must disappear from the selling screen. Switch it on again.
- **P7** Delete a product with no sales. Is it allowed, and is the message clear?
- **P8** Big prices: are thousand separators and decimals shown consistently?
- **P9** As the cashier, are products read-only or hidden?
- **P10** Do categories help on the selling screen, for example as a filter?
- **End state:**
  - The six products are active, with شاي كبير at 15000.00.
  - Throwaway products are deleted or switched off.
  - There are still no sales.

### 3. `selling`: the cashier's first day
**Main shop.** Log in as `cashier` / `cashier5678`, and as the owner only when needed.

- **S1** Try a cash sale before any drawer is open. What happens, and is it explained?
  - Then open the drawer: Register page, starting cash 50000.
- **S2** Build a cart.
  - Tap products, pick sizes, use + / −, the bin and Clear.
  - Check the total by hand. Include شاي صغير 7500.50 × 3 = 22501.50.
- **S3** Search on the selling screen.
- **S4** Cash payment:
  - received less than the total: refused with a clear message
  - exactly the total
  - more than the total: the change must be right
- **S5** Card payment.
- **S6** Pay later for customer `أحمد`. The customer name must be required.
- **S7** Part now, rest later for customer `Sara`. Check that the debt equals the remainder.
- **S8** The receipt.
  - It must show the shop name, items, total, paid, change and order number.
  - Print it (see the printing rule).
  - Order numbers must go up by one.
- **S9** The cart survives:
  - Move to another page and back.
  - Close and reopen the app, and log in as the same cashier: the cart must still be there.
  - Log in as the owner: their cart must be separate.
- **S10** Double-click Pay or confirm very fast. History must show exactly one sale.
- **S11** Press confirm Pay, then immediately `Stop-Process -Name Safqa -Force`.
  - Reopen and log in. There must be exactly one sale, or none, and never two.
  - Is any "pending / saved earlier" message clear?
- **S12** Keyboard:
  - Can you type a quantity?
  - Does Enter confirm?
  - Does Esc close dialogs?
- **S13** With an empty cart, Pay must be disabled or explained.
- **S14** A very large quantity, such as 999. Check the total and the layout, then clear it without paying.
- **S15** As the owner, turn on automatic printing in Settings. After a sale it must print once by itself. Turn it off again.
- Keep a **hand tally** of every sale (number, method, amount, customer) in your report. Later testers check reports against it.
- **End state:**
  - The drawer is **open**.
  - Several sales are done, and debts exist for `أحمد` and `Sara`.
  - Carts are empty.

### 4. `drawer`: running and closing the drawer
**Main shop.** The drawer is open from the selling tester.

- **D1** On the Register page, read what the drawer shows now. Check it against the selling tester's tally.
- **D2** During the day, add to the tally:
  - 2 cash sales
  - 1 card sale
  - a cash debt payment of part of `أحمد`'s debt (on the Debts page)
  - cash in 20000 with a reason
  - cash out 15000 with a reason
  - try cash out with no reason, and with letters or a negative amount
- **D3** Close the drawer and type a counted amount 1000 less than expected.
  - The screen must show expected = start + cash sales + cash debt payments + in − out, the counted amount, and the difference.
  - Check every number by hand.
- **D4** Print the close-out receipt.
- **D5** After closing:
  - Try a cash sale, a card sale and pay later. What happens, and is it explained?
- **D6** Open a new drawer with 30000. Does the list of past drawers show the closed one with the right numbers?
- **D7** Close and reopen the app with the drawer open. It must still be open with the same numbers.
- **D8** What can the cashier do with the drawer, compared with the owner?
- **End state:** a new drawer is **open** with 30000.

### 5. `debts`: debts and customer payments
**Main shop.**

- **De1** The Debts list must show `أحمد` and `Sara` with the right amounts. Check against the earlier tallies.
  - Add pay-later sales for `محمد` and `Ahmad`.
  - Try search and sorting.
- **De2** Open a customer. Is the full history (credit purchases and payments) clear?
- **De3** Receive a payment:
  - cash and card
  - zero, negative, letters
  - more than the balance
  - exactly the balance for `Sara` (she should then show as paid)
- **De4** As the owner, add a debt by hand ("أحمد borrowed 50000"), then edit it, and delete a second test debt. What can the cashier do here?
- **De5** Print a customer statement for `أحمد` and look at the PDF.
- **De6** Name spelling: make tiny pay-later sales for `احمد` (no hamza) and `ahmad ` (lowercase, trailing space). Are they the same customer as `أحمد` / `Ahmad`, or different ones? Would that confuse the shop?
- **De7** Close the drawer, then receive a cash payment. There must be a clear warning that the cash is not in a drawer. Then open a drawer again with 30000.
- **End state:**
  - The drawer is open.
  - Debts exist; Sara's is paid.
  - Your tally is in the report.

### 6. `history-reports`: history, cancelling and reports
**Main shop.**

- **H1** History must list newest first.
  - Search by order number and by customer name.
  - Filter by date and by payment type.
- **H2** Open a sale: the items and payments must show, and the receipt can be reprinted.
- **H3** The owner cancels one cash sale and one pay-later sale.
  - Is there a confirmation? Are they shown as cancelled?
  - The drawer's expected cash must go down by that sale's cash.
  - The debt from the pay-later sale must be cleared.
  - The cashier must not be able to cancel.
- **H4** Reports: Today, This week, This month, and two dates (also a start date later than the end date).
  - Using all earlier tallies, check:
    - total sales and order count
    - the average
    - the cash / card / pay-later split
    - debt collected
    - the top items
- **H5** Are cancelled sales left out of the report, or shown clearly?
- **H6** Print a report and look at the PDF.
- **H7** The payments history page: clear?
- **H8** A period with no sales: is the empty view clear?
- **H9** Are times and dates on receipts and History correct compared with the PC clock? The shop time is Asia/Damascus, so note any difference.
- **End state:** unchanged apart from the two cancelled sales.

### 7. `settings-backup`: settings, backup, restore and recovery
**Main shop.**

- **B1** Settings: change the shop name, receipt top and bottom lines, currency, language, automatic printing. Then Save.
  - Check that they show on the receipt and in the app.
  - Close and reopen: they must be kept.
  - **Put everything back** to the fixed facts at the end of this check: Arabic, "متجر صفقة", SYP, auto-print off. You may keep the receipt lines.
- **B2** Back up now into `safqa-cu\backups\shop-1.<ext>`.
  - Also cancel the file dialog once: you should come back calmly.
- **B3** Make one card sale after the backup, then Restore `shop-1` and confirm.
  - Everyone must be logged out.
  - The sale made after the backup must be gone, and everything earlier must be there.
- **B4** Restore with the wrong password, and with a non-backup file. You should see clear errors.
- **B5** Look in the shop folder for the automatic daily copy made on the first sale of the day.
- **B6** Restore on first open: in a new empty `side-restore` folder, choose "restore a backup", pick `shop-1` and confirm with `owner` / `owner1234`. Logging in must work, and the data must be there.
- **B7** Recovery.
  1. Close the app.
  2. Copy the whole `shop\` folder to `shop-before-recovery\`.
  3. Cut the database in place:
     `$f=[IO.File]::Open("$env:LOCALAPPDATA\Temp\safqa-cu\shop\safqa.db",'Open'); $f.SetLength(4096); $f.Close()`
  4. Start the app.
  - Which screen shows, and does it tell a shop worker what to do?
  - Try Retry, and try restoring `shop-1` from there.
  - **Afterwards, put the shop back:** close the app, delete `shop\` and copy `shop-before-recovery\` back to `shop\`. Then start the app and check that login and data are fine.
- **B8** Force-kill the app during normal use, then start again. The data must be fine.
- **B9** Close the window with the X while a payment dialog is open. Is there any warning? Is anything lost?
- **End state:** the shop is healthy, Arabic, with all the data it had before B3.

### 8. `ux-language`: look and feel on every screen
**Main shop.** It is now full of real-looking data.

- **U1** Arabic: visit every screen as the owner and as the cashier. Check:
  - right to left everywhere
  - no English left over
  - numbers and money aligned
  - mixed Arabic/English product names
  - icons and arrows facing the right way
- **U2** Switch to English and visit every screen: left to right, and no Arabic left over. Switch back to Arabic at the end.
- **U3** Window sizes: maximised, about 1366×768, about 1024×768, half screen. Look for:
  - cut-off buttons
  - overlap
  - missing scroll
  - a hidden total or Pay button
- **U4** Keyboard only:
  - The Tab order must make sense.
  - Enter and Esc must work.
  - The focus must be visible.
- **U5** Messages: are they in plain words, in the right language, not technical (no error codes), and shown long enough to read?
- **U6** Dangerous actions (cancel sale, restore, delete, close drawer, log out with a full cart): is each one confirmed?
  - Look at empty states too, using the `side-english` shop or a new empty `side-…` folder.
- **U7** Consistency across screens:
  - money format (separators, decimals, the currency name)
  - date format
  - button names and colours
- **U8** Speed: is any screen slow, flickering or jumping?
- **U9** Can the buttons be pressed comfortably at a till, with a mouse or a touch screen?
- **U10** A new cashier's first 10 minutes: where would they get stuck? Write it as a short story.
