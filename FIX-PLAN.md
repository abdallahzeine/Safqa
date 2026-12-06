# Safqa: fix and improve plan

Revision: 24 November 2026.

This file holds everything needed to fix the problems found by testing the real app window, and to make the app simpler for a shop worker. It holds all the context the work needs; nothing outside it is required reading.

---

## 1. The app in one page

**What Safqa is.** A simple offline till (POS) for one small shop on one Windows PC. A customer buys something, the cashier rings it up and takes the money, and the shop always knows what it sold and how much money it should have. Arabic first (right to left), English as the other choice.

**People.**
- **Owner:** runs the shop and can do everything.
- **Cashier:** sells and takes payments.

**What the cashier does.**
1. **Log in** with their own name and password. The app opens on the selling screen. **Log out** when leaving the till. Every sale is recorded under the person who made it. A new cashier chooses their own password at first login.
2. **Find a product:** product buttons with a search box on top. Tap a product; if it has sizes (Tea small / Tea large), tap the size. Each tap adds one. **+** and **−** change the quantity.
3. **See the total:** the cart lists every item with price and quantity, and the **total** in large numbers at the bottom. It updates instantly.
4. **Take payment:** press **Pay** and choose one of:
   - **Cash:** type the amount received; the app shows the change to give back.
   - **Card:** one tap. The card machine is separate; the app only notes it was card.
   - **Pay later (debt):** type the customer's name; the customer now owes the money.
   - **Part now, rest later:** type the amount paid now and the customer's name; the rest becomes their debt.
   When confirmed, the sale is saved and gets an order number.
5. **Give a receipt:** shop name, items, total, what was paid, order number. **Print** button. If automatic printing is on, it prints by itself once. Receipts can be printed again from History.
6. **Fix a mistake before paying:** + / −, remove one item, or **Clear**. The cart stays if the cashier steps away or the app closes, and belongs to that cashier only.

**What the owner does.**
1. **Products:** New product → name, optional category, one or more sizes each with its own price → **Save** once. Switch a product **off** to stop selling it; old receipts still show it correctly. A new price applies to the next sale.
2. **Debts:** a list of every customer who owes money and how much. Tap a customer to see what they bought on credit and what they paid back. **Receive payment** → amount → cash or card; the balance goes down straight away. The owner can also add a debt by hand ("Ahmad borrowed 50") and print a statement.
3. **Drawer (Register):** **Open** in the morning with the starting cash. Record cash taken out or put in, with a short reason. In the evening, count the money, type it, **Close**. The app shows what the drawer *should* have, what was counted, and the difference. A close-out can be printed.
   - **Should have = starting cash + cash sales + cash debt payments + cash in − cash out.**
4. **Reports:** Today, This week, This month, or two dates. Shows total sales and number of orders, the average order, **how much came in by cash, card and pay-later**, **money collected from debts**, and the top ten items. Can be printed.
5. **History:** every sale, newest first. Search by order number **or customer name**, filter by date or payment type. Open a sale to see items and payments, reprint the receipt. Only the owner can **Cancel sale**: any cash taken is returned from today's drawer, any debt from that sale is cleared, and the sale stays in History marked cancelled.
6. **Users:** add (name, first password, role), turn off, reset password. The page also shows a log of important actions: who cancelled what, who changed a password.
7. **Backup:** Settings → **Back up now** to a USB stick. **Restore** a backup file → confirm → the shop returns to that day, and everyone logs in again. The app also keeps a daily copy by itself on the first sale of each day.

**Shop settings (owner):** shop name, language, currency, receipt top and bottom lines, automatic printing. Press **Save**.

**First open:** three choices: start a new shop, bring in the old shop data (old database file), or restore a Safqa backup. After that, the app opens to login every time.

**What the app always does.**
- Keeps every sale: once the receipt shows, the sale is saved, even if the power goes off.
- Saves each sale once, even if Pay is pressed twice or the app closes mid-payment.
- Gets the money right, exact to the last cent.
- Works on its own: no internet, no printer needed.

**What it is not:** no stock counting, barcodes, discounts, tax, online shop, or several tills.

**Targets:** Windows 10 and later first. Linux later (the print code must leave a place for it).

---

## 2. How the code is built

### 2.1 Folders

| What | Where |
|---|---|
| Project root | `C:\Users\abdallah\desktop\Safqa` |
| App (React + TypeScript screens) | `frontend/src` |
| Rust core (all money and rules) | `frontend/src-tauri/src` |
| Database tables | `frontend/src-tauri/migrations/0001_initial.sql` (never edit; add `0002_….sql` and register it in `src/migrations.rs`) |
| Command inputs and outputs | Rust `src/dto.rs` + `src/command_names.rs`; React mirror `frontend/src/api/contracts.ts` (Zod). A change to one is a change to both. |
| Rust tests | `frontend/src-tauri/tests/*.rs`, helpers in `tests/common/mod.rs` |
| React tests | `name.test.ts` next to the file (Vitest) |
| Texts | `frontend/src/i18n/types.ts`, `ar.ts`, `en.ts`. The type checker makes sure both languages have every key. |

### 2.2 How a screen talks to Rust

```mermaid
flowchart LR
  subgraph React["React: frontend/src"]
    Page["pages/*.tsx"] --> Fn["small pure functions<br/>utils/*.ts (tested)"]
    Page --> Rec["api/recorded.ts<br/>for writes with a reference"]
    Fn --> Api["api/client.ts<br/>one api.* per command"]
    Rec --> Api
    Api --> Inv["api/desktopInvoke.ts<br/>Zod checks every reply"]
  end
  Inv -- "invoke(name, args)" --> Cmd["*_commands.rs<br/>JSON in, DTO out"]
  subgraph Rust["Rust: frontend/src-tauri/src"]
    Cmd --> Rules["checkout · debts · register · catalog<br/>staff · reports · sales · cancellation"]
    Rules --> Tx["one transaction + activity log"]
  end
  Tx --> DB[("safqa.db")]
```

### 2.3 Fixed rules of the code

- **Money:** integer cents inside Rust and React; strings like `"125.50"` on the wire. No `parseFloat` on money. React only previews; Rust's numbers are the truth.
- **Session:** the session id lives in React memory only. A reload asks Rust who is logged in; a restart needs a new login.
- **Writes with a reference:** `sale_create`, `debt_create`, `debt_payment_create`, `register_open` and `cash_movement_create` carry a UUID `client_reference`. Sending the same request again returns the saved result with `duplicate: true`.
- **Owner-only commands** use `Gate::Admin` and refuse others with error code `forbidden`. Bad input gives code `validation` with details.
- **Sales table today:** `status` is `paid` / `partial` / `debt`; `method` is `cash` / `card` / `other`; plus `amount_paid_cents`, `remaining_cents`, `notes`. Debt collections also appear in `sale_payments` with a `debt_payment_id`.
- **Data folder:** debug builds honour `SAFQA_DATA_DIR`. Normal builds use `%LOCALAPPDATA%\com.safqa.pos`.

### 2.4 Test tools that already exist

**Rust, `tests/common/mod.rs`:** a `Shop` helper that makes a fresh shop in a temp folder.
- `Shop::new()` (set up, owner logged in), `Shop::empty()`, `login(user, pw)`, `logout()`, `stop()` / `start()` / `restart()`
- `call(name, input) -> Result<Value, code>`, `call_err(name, input) -> (code, details)`
- `add_cashier(name)`, `product(name, &[(size, price)]) -> variant ids`, `open_drawer("500.00")`
- `sell(lines, paid, method, customer)`, `try_sell(...)`, and `sale_input(reference, lines, paid, method, customer)` for sending the same reference twice
- `debt(customer, amount)`, `receive(debt_id, amount, method)`, `today_report()`
- `backup_to(path)`, `restore_prepare_from(path)`, `import_prepare_from(path)`

**React, `frontend/src/test/`:**
- `fakeInvoke.ts` mocks Tauri: `fake.reply(command, valueOrFn)`, `fake.fail(command, error)`, `fake.lose(command)` (a lost reply), `fake.calls(command)`.
- `memoryStorage.ts` is a `Storage` stand-in, plus a version whose `setItem` throws.

### 2.5 Commands (run from `frontend/`)

| Purpose | Command |
|---|---|
| All Rust tests / one file | `cargo test --manifest-path src-tauri/Cargo.toml` / `… --test cash_tender` |
| React tests | `npm test` |
| Types + build / lint | `npm run build` / `npm run lint` |
| Rust compile check | `npm run desktop:check` |
| Dev app on a temp folder | `$env:SAFQA_DATA_DIR="$env:TEMP\safqa-dev1"; npm run desktop:dev` |
| Test exe for hand checks | `npx tauri build --debug --no-bundle --target x86_64-pc-windows-msvc` → `src-tauri/target/x86_64-pc-windows-msvc/debug/Safqa.exe` |

---

## 3. How we work

1. **List the functions first.** For each: name, what goes in, **exactly what comes out**, and who uses the output. The tables in section 7 are these lists.
2. **Write the test before the function.** It calls the function with a real input and checks the exact output. It fails first. That is expected.
3. **Write the function until the test passes**, then the next test.
4. **Expected outputs come from the shop rules (section 1) and the worked examples here**, never computed the way the code computes them.
5. **Mock only the outside world:** Tauri `invoke`, `localStorage`, file dialogs, the clock, and the printer. Our own functions are always real.
6. **Only the planned tests.** Screens have no tests; they are checked by build, lint and the hand run in step 6.
7. **One goal per file.** A new function gets its own small file and its own test file.
8. **Never touch real data.** Tests make their own temp shop. Never read or write:
   - `%LOCALAPPDATA%\Safqa-development\` (the old shop data; the only copy)
   - `%LOCALAPPDATA%\com.safqa.pos\` (the owner's own trial shop)
9. **Who does what:** the main session plans and checks; coding agents (Sonnet 5.5, extra-high effort) write code from this file, one sub-step at a time.
10. **No commits** unless the owner asks. Never commit secrets or `.claude/settings.local.json`.
11. **Record progress** only in section 11 of this file.

**Done for every sub-step:** its new tests pass, all old tests pass (`cargo test`, `npm test`), `npm run build` is clean and `npm run lint` has 0 errors.

---

## 4. Decisions

These are the defaults. The owner can change any line before work starts.

| # | Decision | Why |
|---|---|---|
| D1 | **Remove the Payments page.** Sale details show their payments, a customer's panel shows their payments, Reports shows totals. | Not in the shop rules. It repeated other screens, called debt collections "Sale", and its total disagreed with Reports. |
| D2 | **Pay opens one panel with four big choices: Cash, Card, Pay later, Part now.** Card saves with one tap. No second "Confirm" step. | The shop rules say exactly this. The two-step flow and two separate controls caused the money bugs. |
| D3 | **Rust checks the cash received.** Less than due is refused. The cash received is stored with the sale so every receipt (and reprint) shows it and the change. | Rust owns the money. A 0.01 short payment was saved as fully paid. |
| D4 | **Remove "Other" and the sale note from checkout.** Old imported sales with "Other" still show it. | Not in the shop rules. "Other" ended up holding a debt. |
| D5 | **Product names must be different** (ignoring case and extra spaces). Names are at most 80 characters. | Two products with the same name and different prices reached the till. |
| D6 | **Similar customer names: suggest, never merge.** Typing "احمد" suggests "أحمد". The cashier picks or keeps typing. | أحمد and احمد became two customers. Merging by itself could join two real people. |
| D7 | **Manual debts are owner-only.** Cashiers still receive payments. | The shop rules say so. Cashiers could add debts. |
| D8 | **Changing the currency asks first:** "Old sales will show the new currency name. Amounts are not converted." | Old sales were silently relabelled (SYP → USD, same numbers). |
| D9 | **One language control, in Settings.** The top-bar switch is removed. | Two switches disagreed with each other. |
| D10 | **The side menu always shows page names.** | The icon-only menu made people hover to find pages. |
| D11 | **Native printing from Rust, no print dialog.** One document builder for the screen and the paper. Windows first; Linux later uses the same documents. Default paper 80 mm, 58 mm as a setting. Every document prints on the receipt printer. | The browser print path printed blank pages, missing lines, English labels and UTC times, and stopped checkout for a click. |
| D12 | **Success popups go.** What changed on screen is the confirmation. Errors show at the field; warnings show as a banner on the page. | Popups stacked at the bottom-left, far from the problem. |
| D13 | **Not fixed, on purpose:** Windows' own file-dialog buttons (they follow the Windows language; we set an Arabic title); a sort control for the debt list (it is always sorted by balance); a prompt when logging out with a full cart (the cart is kept for that person). | Out of our hands, or not a problem. |

---

## 5. Every problem and where it is fixed

Severity: **C** critical (money wrong), **M** major, **m** minor, **O** overkill to remove.
"How to check" is what the step-6 test run checks on the real window.

### 5.1 Money and records

| ID | What was wrong | How to check it is fixed | Sev | Fixed in |
|---|---|---|---|---|
| F1 | 3,999.99 cash for a 4,000.00 sale saved as fully paid; the drawer then expected 0.01 too much. | Cash 3,999.99 → "0.01 short", cannot save. | C | 1.1, 2.1 |
| F2 | Reports chart counted unpaid debt as cash (cash 47,500.00, real 29,250.25); pay-later showed as "Cash" or "Other". | Reports shows cash, card and pay-later as they really came in; they add up to total sales. | C | 1.2, 3.4 |
| F3 | Reports had no "money collected from debts" figure. | Reports shows "Collected from debts". | M | 1.2, 3.4 |
| F4 | Cashiers could add manual debts. | Cashier sees no Add debt; Rust refuses with `forbidden`. | M | 1.3, 3.2 |
| F5 | History search could not find a sale by customer name. | Searching "محمد" finds his sales. | M | 1.4 |
| F6 | Two products with the same name, different prices, both at the till. | Saving a second "Soap" is refused with a clear message. | M | 1.5, 3.5 |
| F7 | A 512-character name saved and was cut off on the selling card. | Names over 80 characters are refused; cards show 2 lines and the full name on hover. | m | 1.5, 2.5 |
| F8 | Changing the currency silently relabelled every old sale and receipt. | Changing currency asks first (D8). | M | 3.7 |
| F9 | History called a fully unpaid sale "Cash". | Unpaid sale shows "Pay later"; part-paid shows "Part paid". | M | 3.3 |
| F10 | Payments page called debt collections "Sale"; its total (57,511.00) disagreed with Reports (53,511.00). | Page is gone (D1). | M | 3.9 |
| F11 | Drawer reasons written by the app were English in the Arabic shop: "Debt payment أحمد", "Cancel sale #20". | New reasons are written in the shop's language. | m | 1.6 |

### 5.2 Till and drawer

| ID | What was wrong | How to check it is fixed | Sev | Fixed in |
|---|---|---|---|---|
| F12 | Cash with the drawer closed saved first, then warned. A green and a yellow popup together. | The till shows "Drawer closed" with an Open button before paying; the cash choice repeats it. | M | 2.2 |
| F13 | At 1024×768 the total and the Pay button scrolled out of sight; at half-screen a 4-item cart hid Pay. | Total and Pay always visible at maximised, 1366×768, 1024×768 and half-screen. | M | 2.3 |
| F14 | Close drawer filled "counted" with the expected amount and showed "no difference". | Counted starts empty; Close is disabled until a count is typed. | M | 3.1 |
| F15 | Two steps to sell ("Save sale", then "Confirm sale"), even for card. | Pay → choice → done. Card is one tap. | M | 2.1 |
| F16 | Checkout showed three money boxes (amount paid, cash received, change). "Paid" stayed full when less cash was typed. | Cash shows only "Received" and "Change"/"Short". | M | 2.1 |
| F17 | The customer field appeared only after typing the paid amount; the dialog jumped. | Pay later and Part now show the name field at once; nothing jumps. | m | 2.1 |
| F18 | Enter in "cash received" did nothing. | Enter saves when the amount is enough. | m | 2.4 |
| F19 | Closing the window during payment lost the cash typed, without a warning. | The typed cash comes back after reopening. | m | 2.4 |
| F20 | Clear emptied the cart in one click, no undo. | "Cart cleared · Undo" for 5 seconds. | m | 2.5 |
| F21 | Categories past the first few were hidden behind a small arrow; "Popular", "New", "No category" took the space. | All real categories visible (they wrap); only "All" is extra. | m, O | 2.5 |
| F22 | Small targets: cart +/− and ×, category arrows, close row buttons. | Every button at the till is at least 44 px tall and apart. | m | 2.5 |
| F23 | Close-out showed staff as numbers ("2") and English labels. | Close-out shows names and the shop's language. | m | 3.1, 5.1 |

### 5.3 Debts, history, reports, products, users

| ID | What was wrong | How to check it is fixed | Sev | Fixed in |
|---|---|---|---|---|
| F24 | A customer's open history kept an old balance after a payment, until selected again. | After a payment the panel shows the new balance at once. | M | 3.2 |
| F25 | أحمد and احمد became two customers, without a prompt. | Typing "احمد" suggests "أحمد" (D6). | m | 3.2, 2.1 |
| F26 | Debts showed the same data twice (chips and a table) plus filters; empty payments said "no payments match the filter" with no filter. | One customer list sorted by balance; tap → one panel. | m, O | 3.2 |
| F27 | The cancel-sale prompt did not say how much cash to give back or whose debt is cleared. | Prompt says "Give back 4,000.00 cash" or "Clears محمد's debt of 2,500.00". | m | 3.3 |
| F28 | Reports used a percentage chart, and showed raw keys "today", "this_week", "this_month". | Plain numbers; period names translated. | m, O | 3.4 |
| F29 | Date ranges showed red errors while typing; a reversed range said only "invalid". | Errors only after a full date; reversed range says "From is after To". | m | 4.3 |
| F30 | A too-big price got "enter a positive price with two decimals". | "Price is too big (max 9,999,999,999.99)". | m | 3.5 |
| F31 | The red × on the last size did nothing and said nothing. | It is hidden, with the note "A product needs at least one size". | m | 3.5 |
| F32 | An unlabeled on/off switch on each size; a 3-way Active/All/Off filter that hid products just turned off. | No switch per size; one list, turned-off products greyed with "Turn on". | m, O | 3.5 |
| F33 | A cashier's empty Products screen said "add your first product", but they have no Add button. | Cashier text: "No products yet. Ask the owner to add them." | m | 4.4 |
| F34 | The audit log showed raw data: "update", "user #4", "is_active: false", plus 6 × 7 filters. | Plain sentences, e.g. "turned off user temp1"; no filters. | m, O | 3.6 |
| F35 | Turning a user off happened in one click. | Asks "Turn off temp1?". | m | 3.6 |
| F36 | Roles showed as "user" / "admin" in the top bar. | "Cashier" / "Owner" in the shop's language. | m | 3.6, 4.5 |

### 5.4 Settings, backup, setup, recovery, login

| ID | What was wrong | How to check it is fixed | Sev | Fixed in |
|---|---|---|---|---|
| F37 | Recovery said "a restore or import was interrupted" when the database was simply damaged. | A cut-off database says "The shop data file is damaged". | m | 1.7, 3.8 |
| F38 | The backup date showed "Unknown" on first-open restore and in recovery. | The same date shows everywhere. | m | 1.8 |
| F39 | Restore gave no shop name or counts to check before replacing data, and no "done" message after. | Restore shows shop name, date, products, sales, open debts; after restore the login says "Restored to 23/11/2026 15:52". | m | 1.8, 3.7 |
| F40 | Recovery did not offer the daily copy. | Recovery lists the daily copies with dates; one tap restores. | m | 1.9, 3.8 |
| F41 | A new English shop got the Arabic receipt footer "شكراً لكم". | English shop footer is "Thank you". | m | 1.10 |
| F42 | The import preview showed 13 counts ("user roles", "activity entries" …). | Shows products, sales, debts, staff; the rest folded under "Details". | m, O | 3.8 |
| F43 | Empty login said "wrong username or password". | "Type your username" / "Type your password" at the field. | m | 3.8 |
| F44 | Short staff password showed the browser's English message. | The app's own message in the shop's language. | m | 4.5 |
| F45 | Two language switches that disagreed. | One, in Settings (D9). | m, O | 3.7, 4.1 |
| F46 | Settings put Save, Back up and Restore below the fold. | Save bar stays visible; backup is its own short section. | m | 3.7 |

### 5.5 The whole app

| ID | What was wrong | How to check it is fixed | Sev | Fixed in |
|---|---|---|---|---|
| F47 | Side menu was icons only; Register and Payments looked alike. | Names always shown (D10). | m | 4.1 |
| F48 | F5 / Ctrl+R dropped you back to Selling. | Reload keeps the page. | m | 4.1 |
| F49 | Popups at the bottom-left, stacking, gone too fast; success and warning together. | D12. | m, O | 4.2 |
| F50 | Dates written differently in tables, the header and receipts. | One format everywhere: `23/11/2026 15:54`. | m | 4.3 |
| F51 | Empty screens in a new shop blamed a filter ("No matching results"). | "No sales yet", "No products yet" … ; filter text only when a filter is on. | m | 4.4 |
| F52 | English left in Arabic mode (date pickers, labels, codes). | No English word in Arabic mode except product and customer names typed in English. | m | 4.5 |

### 5.6 Printing (all fixed by native printing, step 5)

| ID | What was wrong | How to check it is fixed | Sev |
|---|---|---|---|
| F53 | A reprinted receipt printed only the header: no items, totals or payment. | Reprint matches the first print line for line. | M |
| F54 | Change missing from the receipt. | Receipt shows "Received 5,000.01" and "Change 1,000.01". | M |
| F55 | Auto-print stopped checkout with an English Windows print dialog. | Auto-print prints with no dialog; the till is free at once. | M |
| F56 | A one-item receipt split over 2 pages with a big blank area. | One receipt = one strip of paper. | m |
| F57 | Close-out: blank second page, English labels, staff as numbers. | One strip, shop language, names. | m |
| F58 | Debt statement for 4 entries on 2 pages, English labels, UTC times. | One strip, shop language, local times. | M |
| F59 | Report printed tiny against the right edge (Arabic cut), blank second page. | One strip, nothing cut. | m |
| F60 | Printed times in UTC. | Printed times match the PC clock. | m |

---

## 6. Order of work

```mermaid
flowchart TD
  S1["Step 1: Rust rules<br/>money first: cash check, report split,<br/>owner-only debts, search, names,<br/>reasons, recovery, restore info"] --> S2["Step 2: The till<br/>Pay panel, drawer notice,<br/>total always visible, keyboard"]
  S2 --> S3["Step 3: Other screens<br/>Register, Debts, History, Reports,<br/>Products, Users, Settings,<br/>Setup / Recovery / Login, remove Payments"]
  S3 --> S4["Step 4: Whole app<br/>menu, messages, dates,<br/>empty states, English sweep"]
  S1 --> S5["Step 5: Native printing<br/>documents, render, Windows printer,<br/>settings, remove browser print"]
  S4 --> S6["Step 6: Second test run<br/>on the real window"]
  S5 --> S6
```

- Step 1 goes first because screens in steps 2–3 use its new outputs.
- Step 5 only touches printing files, so it can run beside steps 2–4. The printer fields in Settings join after 3.7.
- One sub-step = one agent run. Run them in the order written.

---

## 7. Steps

### Step 1: Rust rules

#### 1.1 Cash received: refuse short, keep the change (F1, F54, D3)

Now: `SaleCreate` has `method`, `amount_paid`, `customer_name`, `notes`. The cash handed over lives only on the screen (`SalesPage.tsx`, "Rust never sees it"), so React sent the full total as paid.

New migration `migrations/0002_cash_received.sql`:
```sql
ALTER TABLE sales ADD COLUMN cash_received_cents INTEGER
  CHECK (cash_received_cents IS NULL OR cash_received_cents BETWEEN 0 AND 999999999999);
```
Register it in `src/migrations.rs`. Backups made before it must still restore (they are migrated on open). Old sales keep `NULL`.

| Function | In | Out | Used by |
|---|---|---|---|
| `checkout::check_tender(method, amount_paid, cash_received)` | method, paid cents, optional received cents | `Ok(Option<change cents>)` or error `cash_short {short_by}` / `validation {field:"cash_received"}` | `sale_create` |
| `SaleCreate.cash_received` | new optional money string | — | `check_tender` |
| `Sale.cash_received`, `Sale.change` | new optional money strings in the reply and in sale details | — | receipt document (5.1), React |

Rules:
- `cash_received` is allowed only with method `cash`. With card it is `validation`.
- If present, it must be ≥ `amount_paid`. Otherwise `cash_short` with `short_by`.
- Change = received − paid. The drawer still counts `amount_paid`, never the received amount.

Tests, `tests/cash_tender.rs` (Soap at 4000.00, drawer open at 500.00):
1. Cash, paid 4000.00, received 3999.99 → `cash_short`, `short_by: "0.01"`. History count unchanged.
2. Cash, paid 4000.00, received 5000.01 → sale `paid`, `cash_received: "5000.01"`, `change: "1000.01"`.
3. Drawer after test 2 expects 500.00 + 4000.00 = 4500.00 (not 5500.01).
4. Card with received 4000.00 → `validation`.
5. Part cash: paid 1250.25, received 1250.25, customer Sara → `partial`, change `"0.00"`, debt 2749.75.
6. Cash with no `cash_received` → works as before, `change: null` (old clients and imports).
7. Same reference sent twice with received 5000.01 → second reply `duplicate: true`, same `change: "1000.01"`.
8. Sale details read back after restart → still `cash_received: "5000.01"`, `change: "1000.01"`.

Also: `contracts.ts` gains the new fields; `tests/common/mod.rs` gains `sell_cash(lines, paid, received)`.

#### 1.2 Report split: cash, card, pay later, collected (F2, F3)

Now: `reports.rs` `sale_totals` adds each sale's **whole total** to its method, so unpaid amounts land on "cash".

| Function | In | Out | Used by |
|---|---|---|---|
| `reports::checkout_split(rows)` | active sales of the period | `{cash, card, other, pay_later}` cents: cash/card/other = `amount_paid` by method; pay_later = sum of `remaining` | `report_get` |
| `Report.split` | replaces `by_method` in the reply | `{cash, card, other, pay_later}` money strings | Reports page (3.4), report document (5.1) |
| `Report.collections.total` | already exists | money collected from debts in the period | same |

Rule: `cash + card + other + pay_later = total sales` for active sales. Cancelled sales are left out. Debt collections never enter `split`.

Tests, `tests/report_split.rs`. Worked example, one day:
- Sale A: Soap 4000.00, cash, paid in full.
- Sale B: Soap 4000.00, card.
- Sale C: Water 2500.00, pay later, محمد.
- Sale D: Soap 4000.00, part cash 1250.25, Sara.
- Sale E: Soap 4000.00, cash, then cancelled.
- Payment: 250.25 cash on Sara's debt.

1. Today → `split.cash "5250.25"`, `card "4000.00"`, `pay_later "5249.75"`, `other "0.00"`. Total sales `"14500.00"`, 4 orders.
2. `collections.total "250.25"`, and it is not inside `split.cash`.
3. Cash + card + other + pay_later = total sales (check the numbers above: 5250.25 + 4000.00 + 0.00 + 5249.75 = 14500.00).
4. Cancelled E appears only in the cancelled figures: 1 sale, 4000.00.

#### 1.3 Manual debts: owner only (F4, D7)

Now: `debt_writes.rs` `debt_create` uses `Gate::Staff`. Change it to `Gate::Admin`. Debt payments stay open to cashiers.

Tests, `tests/debt_roles.rs`:
1. Cashier `debt_create` "أحمد" 1.00 → `forbidden`; no debt row.
2. Owner `debt_create` "أحمد" 50.00 → saved.
3. Cashier `debt_payment_create` 10.00 cash on that debt → saved; balance 40.00.

#### 1.4 History search by customer name (F5)

Now: `sales.rs` matches the order number or the cashier's username. Add: a debt of that sale whose customer name contains the search (case-insensitive).

Tests, `tests/history_search.rs` (sales: #1 cash, #2 pay later "محمد", #3 pay later "Sara", … up to #14):
1. Search "محمد" → only #2.
2. Search "sara" → only #3.
3. Search "4" → #4 and #14 (order numbers still match).
4. Search "cashier" → the sales made by user `cashier`.

#### 1.5 Product names: no duplicates, at most 80 characters (F6, F7, D5)

| Function | In | Out | Used by |
|---|---|---|---|
| `catalog::name_key(name)` | product name | trimmed, inner spaces collapsed, lowercased | `product_save` |
| `product_save` | as today | new errors: `duplicate_name {name}` (the existing product's name) and `name_too_long {max: 80}` | Products page (3.5) |

Tests, `tests/product_names.rs`:
1. "Soap" exists. Save new " soap " → `duplicate_name`, `name: "Soap"`.
2. Edit "Soap" itself and save with the same name → OK.
3. "Soap" turned off. Save new "Soap" → `duplicate_name` (the message tells the owner to turn the old one back on).
4. An 81-character name → `name_too_long`, `max: 80`. 80 characters → OK.
5. "شاي" and "شاي " → duplicate.

#### 1.6 Drawer reasons in the shop's language (F11)

Now: `cancellation.rs` writes `Cancel sale #{n}` and `debt_payments.rs` writes `Debt payment {name}`.

| Function | In | Out | Used by |
|---|---|---|---|
| `register::system_reason(kind, language, arg)` | `CancelRefund` / `DebtCollection`, `ar`/`en`, order number or name | the reason text | cancellation, debt payments |

Tests, `tests/drawer_reasons.rs`:
1. Arabic shop, cancel cash sale #20 → movement reason `"إلغاء البيع #20"`.
2. Arabic shop, cash debt payment from أحمد → `"تحصيل دين: أحمد"`.
3. English shop → `"Cancelled sale #20"` and `"Debt collection: Ahmad"`.
Old rows stay as they are.

#### 1.7 Recovery says what really happened (F37)

Now: in `state.rs` `Store::startup`, when `db::replacement_pending` is true and reconciling finds no evidence, the app falls through to `RecoveryReason::ReplacementInterrupted`. A damaged database file with left-over side files (`safqa.db-wal`, `-shm`) took this path.

Rule: `ReplacementInterrupted` only when there is real evidence of an unfinished restore or import. A database that cannot be opened → `CorruptDatabase`.

Tests, `tests/recovery_reason.rs`:
1. Make a shop with one sale, stop it, cut `safqa.db` to 4096 bytes (leave any side files), start → `app_status` = recovery, reason `corrupt_database`.
2. Same, with no side files → `corrupt_database`.
3. A real unfinished restore (start a restore and stop between prepare and apply, the way the existing restore tests do) → still `replacement_interrupted`.
First write test 1 and watch it fail; then find the exact cause.

#### 1.8 Restore shows the date and the counts everywhere (F38, F39)

Now: `candidate.rs` hides the backup date when the restore is "public" (first open and recovery), and leaves the counts empty.

| Function | In | Out | Used by |
|---|---|---|---|
| `restore_prepare` (all three places) | backup file | always `backup_created_at` and `counts {products, sales, open_debts, users}`, plus `shop_name` | Settings restore, first-open restore, Recovery (3.7, 3.8) |

Tests, `tests/restore_preview.rs`:
1. Shop "متجر صفقة" with 2 products, 3 sales, 1 open debt, 2 users → `backup_to`. Prepare it from Settings → date not null, shop name, counts `2 / 3 / 1 / 2`.
2. A fresh empty shop (first open) prepares the same file → same date, name and counts.
3. A shop in Recovery prepares the same file → same.

#### 1.9 Daily copies listed for restore (F40)

The app keeps `backups/daily/auto-YYYYMMDD-HHMMSS-<id>.sqlite3` in the shop folder (`daily_backup.rs`).

| Function | In | Out | Used by |
|---|---|---|---|
| new command `daily_copies_list` (works in Recovery and from Settings) | — | newest first: `[{path, created_at}]`, at most 14 | Recovery (3.8), Settings (3.7) |

Tests, `tests/daily_copies.rs`:
1. A shop with two daily copies on two days → two entries, newest first, dates from inside the files.
2. A non-copy file in that folder is ignored.
3. In Recovery, the list still works, and `restore_prepare` on the newest entry returns its date and counts.

#### 1.10 Setup footer follows the language (F41)

Now: `setup.rs` always writes `receipt_footer = "شكراً لكم"`.

Test, add to `tests/first_open.rs`:
1. New shop in English → `receipt_footer "Thank you"`.
2. New shop in Arabic → `"شكراً لكم"`.

---

### Step 2: The till (Sales page)

Diagram: paying at the till.

```mermaid
flowchart TD
  Cart["Selling screen<br/>cart + total always visible<br/>Pay button always visible"] -->|"drawer closed"| Notice["Banner: Drawer closed<br/>[Open drawer] button"]
  Cart -->|"Pay (or F2)"| Panel["Pay panel: 4 big choices"]
  Panel --> Cash["Cash<br/>type Received"]
  Panel --> Card["Card<br/>one tap"]
  Panel --> Later["Pay later<br/>type customer name"]
  Panel --> Part["Part now<br/>amount + name<br/>cash or card"]
  Cash --> CC{"payInput:<br/>received ≥ total?"}
  CC -->|"no"| Short["Shows: 0.01 short<br/>Save disabled"]
  CC -->|"yes"| Chg["Shows: Change 1,000.01<br/>Enter = save"]
  Later --> NC{"name typed?"}
  Part --> PC{"0 < amount < total<br/>and name typed?"}
  NC -->|"similar name exists"| Sug["Suggest: أحمد (owes 51,500.00)"]
  Chg --> Send["sale_create<br/>with cash_received"]
  Card --> Send
  NC -->|"yes"| Send
  PC -->|"yes"| Send
  Send --> R{"Rust: check_tender,<br/>prices, drawer"}
  R -->|"cash_short"| Short
  R -->|"price_changed"| Upd["Cart updated<br/>banner: prices changed"]
  R -->|"lost reply"| Chk["Checking… then<br/>saved or pending banner"]
  R -->|"saved"| Rcpt["Receipt on screen<br/>auto-print if on<br/>cart empty"]
  Rcpt -->|"cash, no drawer open"| Warn["Banner: cash not in a drawer"]
```

#### 2.1 Pay panel with four choices (F15, F16, F17, F25, D2, D4)

Now: a Cash/Card/Other choice sits in the cart; "Save sale" opens a dialog with Paid/Partial/Debt, amount paid, remaining, cash received, change, customer, note, then "Confirm sale".

New: **Pay** opens one panel. Choices: **Cash · Card · Pay later · Part now**. No note. No "Other".

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `payInput(choice, totalCents, form)` | `utils/payInput.ts` | choice; total; form `{received, amount, name, partMethod}` as typed text | `{ok: {method, amount_paid, cash_received?, customer_name?}}` or `{error: 'cash_short', shortCents}` / `'need_amount'` / `'need_name'` / `'part_not_less'` / `'bad_amount'` | Pay panel → `buildSaleInput` |
| `changeOrShort(totalCents, receivedText)` | same file | total, typed text | `{changeCents}` / `{shortCents}` / `null` (empty or not a number) | the live line under "Received" |
| `similarCustomers(input, names)` | `utils/customerNames.ts` (3.2) | typed name, known customer names | names that match after folding, different from what was typed | Pay later / Part now name field |

Tests, `utils/payInput.test.ts` (total 4000.00 = 400000 cents):
1. Cash, received "3999.99" → `{error:'cash_short', shortCents: 1}`.
2. Cash, received "5000.01" → `{ok:{method:'cash', amount_paid:'4000.00', cash_received:'5000.01'}}`.
3. Cash, received "" → `{error:'need_amount'}`.
4. Card → `{ok:{method:'card', amount_paid:'4000.00'}}` (no `cash_received`).
5. Pay later, name "" → `need_name`. Name " أحمد " → `{ok:{method:'cash', amount_paid:'0.00', customer_name:'أحمد'}}`.
6. Part now, "1250.25", Sara, cash → `{ok:{method:'cash', amount_paid:'1250.25', cash_received:'1250.25', customer_name:'Sara'}}`.
7. Part now, "4000.00" → `part_not_less`; "0" → `bad_amount`; "12.345" → `bad_amount`.
8. Part now by card, "1000.00", Sara → `{ok:{method:'card', amount_paid:'1000.00', customer_name:'Sara'}}`.
9. `changeOrShort(400000, "5000.01")` → `{changeCents: 100001}`; `"3999.99"` → `{shortCents: 1}`; `"abc"` → `null`.

Screen: the panel never moves when a message appears (fixed-height message line). Card saves on tap. Old sales with "Other" still display it.

#### 2.2 Drawer notice before cash (F12)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `drawerNotice(drawerOpen, choice)` | `utils/drawerNotice.ts` | is a drawer open; current choice or `null` | `'open_drawer'` when closed and choice is `null`, cash, or part-cash; otherwise `null` | Selling banner, Pay panel |

Tests: (false, null) → `'open_drawer'`; (false, cash) → `'open_drawer'`; (false, card) → `null`; (false, part by card) → `null`; (true, cash) → `null`.

Screen: the selling screen reads the drawer state on load and after Open/Close. The banner has an **Open drawer** button that opens the same dialog as the Register page. Saving cash with no drawer is still allowed (Rust allows it) and keeps its after-save warning.

#### 2.3 Total and Pay always visible (F13)

Screen only. The cart's total and the Pay button sit in a footer that never scrolls away. At widths below 1100 px the cart becomes a bottom bar (item count · total · Pay) that opens the full cart. Check by hand at maximised, 1366×768, 1024×768 and half-screen, with 1, 4 and 12 lines.

#### 2.4 Keyboard and the typed cash (F18, F19)

- The Pay panel is a form: Enter saves when `payInput` returns `ok`; Esc closes the panel; focus starts in the first field of the choice.
- Keys: F2 = Pay, 1–4 = choices while the panel is open.
- The typed `received` / `amount` / `name` are part of the saved cart draft, so they survive closing the window.

Test, add to `utils/cartPersistence.test.ts`: save a draft with `received: "5000"` → load returns `received: "5000"`. An old saved draft without the field still loads.

#### 2.5 Simpler product area (F7, F20, F21, F22)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `categoryChips(products)` | `utils/categoryChips.ts` | active products | `[{key:'all', count}]` then one chip per category, sorted by name, with counts; products with no category only under All | category row |

Tests: products [Rice "Food", Tea "Drinks", Soap "", Sugar "Food"] → `all 4`, `Drinks 1`, `Food 2`. No "popular", "new" or "none" keys.

Screen:
- Category chips wrap onto a second line instead of scrolling.
- Product cards show at most 2 lines of the name and the full name on hover.
- Every till button is at least 44 px; cart-line buttons are spaced apart.
- **Clear** empties the cart and shows "Cart cleared · Undo" for 5 seconds; Undo puts the same lines back.

---

### Step 3: Other screens

#### 3.1 Register: count from empty, names not numbers (F14, F23)

Diagram: closing the drawer.

```mermaid
flowchart TD
  Reg["Register page<br/>drawer #3 open<br/>start 30,000.00"] --> Close["Close drawer"]
  Close --> Form["Should have: 30,000.00<br/>(start + cash sales + cash debt payments<br/>+ cash in − cash out)<br/>Counted: [empty]"]
  Form --> F{"closeDifference:<br/>count typed and valid?"}
  F -->|"empty or bad"| Dis["Close disabled<br/>hint: count the cash and type it"]
  F -->|"yes"| Diff["Difference shown live<br/>red if short, green if exact"]
  Diff --> Conf["Close → Rust closes<br/>expected, counted, difference saved"]
  Conf --> Print["Close-out on screen<br/>names, shop language<br/>Print (native, step 5)"]
  Conf --> Hist["Session history updated"]
```

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `closeDifference(countedText, expectedCents)` | `utils/closeDifference.ts` | typed count, expected cents | `{countedCents, differenceCents}` or `null` | close form |

Tests: (`""`, 7750050) → `null`; (`"76500.50"`, 7750050) → `{countedCents: 7650050, differenceCents: -100000}`; (`"77500.50"`, 7750050) → difference `0`; (`"abc"`, …) → `null`.

Screen: counted starts empty; Close is disabled until `closeDifference` is not `null`. Opened by / closed by show user names (the close-out reply already carries the user ids; resolve names on screen, and in Rust for the printed document in 5.1).

#### 3.2 Debts: one list and one panel (F4, F24, F25, F26)

Diagram: a customer pays back.

```mermaid
flowchart TD
  List["Debts page<br/>one list: customer · balance<br/>sorted by balance, search on top<br/>shop total owed at the top"] -->|"tap customer"| Panel["Customer panel<br/>balance · bought on credit · paid back<br/>[Receive payment] [Statement]<br/>owner only: [Add debt]"]
  Panel --> Pay["Receive payment<br/>amount · cash or card · [Pay all]"]
  Pay --> V{"amount > 0 and<br/>≤ balance?"}
  V -->|"no"| Err["Message at the field"]
  V -->|"yes"| R["debt_payment_create"]
  R -->|"saved"| Ref["Reload this customer<br/>and the list<br/>new balance shown at once"]
  R -->|"cash, no drawer open"| W["Banner: cash not in a drawer"]
  R -->|"lost reply"| Chk["Checking… saved or pending"]
  Panel -->|"owner: Add debt"| Add["name · amount<br/>similar name suggested"]
```

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `foldName(name)` | `utils/customerNames.ts` | any name | trimmed, inner spaces collapsed, lowercased, أ إ آ → ا, ة → ه, ى → ي, no tatweel (ـ) or harakat | `similarCustomers` |
| `similarCustomers(input, names)` | same | typed name, known names | known names whose fold equals the input's fold, and whose raw text differs | Pay panel (2.1), Add debt |

Tests, `utils/customerNames.test.ts`:
1. `foldName(" أحمد ")` → `"احمد"`; `foldName("فاطمة")` → `"فاطمه"`; `foldName("Ahmad ")` → `"ahmad"`.
2. `similarCustomers("احمد", ["أحمد","Ahmad","Sara"])` → `["أحمد"]`.
3. `similarCustomers("أحمد", ["أحمد"])` → `[]` (same name, nothing to suggest).
4. `similarCustomers("ahmad", ["Ahmad","احمد"])` → `["Ahmad"]`.

Screen: remove the chips, the status filter and the second table. After any payment, add or edit, reload the open customer and the list. The cashier sees no Add debt, Edit or Delete. The customer panel opens beside the list (or as a dialog on small windows).

#### 3.3 History: honest labels and a clear cancel prompt (F9, F27)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `saleKind(sale)` | `utils/saleKind.ts` | sale `{status, method}` | `'later'` if status debt; `'part'` if partial; else `'cash'` / `'card'` / `'other'` | History list, sale details |
| `cancelConsequence(sale)` | `utils/cancelConsequence.ts` | sale with payments and customer | `{refundCents, refundMethod: 'cash'|'card'|null, clearsDebtOf: name|null, debtCents}` | cancel prompt |

Tests:
1. `saleKind({status:'debt', method:'cash'})` → `'later'`; `{status:'partial', method:'card'}` → `'part'`; `{status:'paid', method:'card'}` → `'card'`.
2. `cancelConsequence(#20: paid 4000.00 cash)` → `{refundCents: 400000, refundMethod: 'cash', clearsDebtOf: null, debtCents: 0}`.
3. `cancelConsequence(#16: pay later 2500.00, محمد)` → `{refundCents: 0, refundMethod: null, clearsDebtOf: 'محمد', debtCents: 250000}`.
4. Part sale 1250.25 cash of 4000.00, Sara → `{refundCents: 125025, refundMethod: 'cash', clearsDebtOf: 'Sara', debtCents: 274975}`.

Screen: the prompt reads like "Cancel sale #20? Give back 4,000.00 cash from the drawer." The search box placeholder says "Order number, customer or cashier". The method filter offers Cash, Card, Pay later, Part paid.

#### 3.4 Reports: plain numbers (F2, F3, F28)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `reportLines(report)` | `utils/reportLines.ts` | report reply | `[{key:'cash'}, {key:'card'}, {key:'later'}, {key:'collected'}]` each with cents; `{key:'other'}` only when above 0 | Reports page |

Tests: the 1.2 worked example → cash 525025, card 400000, later 524975, collected 25025; no `other`. With other 1000 → `other` included after card.

Screen: remove the percentage chart. Show the lines as large numbers under the totals. Period names come from the texts (no raw `today`, `this_week`, `this_month`, `custom`).

#### 3.5 Products: one list, clear messages (F6, F7, F30, F31, F32)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `priceProblem(text)` | `utils/priceProblem.ts` | typed price | `'required'`, `'not_number'`, `'too_many_decimals'`, `'not_positive'`, `'too_big'`, or `null` | product form |

Tests: `""` → `required`; `"abc"` → `not_number`; `"1.234"` → `too_many_decimals`; `"0"` and `"-1"` → `not_positive`; `"99999999999"` → `too_big`; `"7500.50"` → `null`.

Screen:
- One list. Turned-off products are greyed at the bottom with **Turn on**. Remove the Active/All/Off filter.
- Remove the on/off switch on each size. Removing a size that has sales uses the existing "protected history" question.
- The last size has no × and shows "A product needs at least one size".
- `duplicate_name` and `name_too_long` (from 1.5) show at the name field.

#### 3.6 Users: plain audit, confirm turn-off, role names (F34, F35, F36)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `auditSentence(entry, t)` | `utils/auditSentence.ts` | `{action, entity, entity_label, details}`, texts | one sentence in the shop language, without the actor (the actor has its own column) | audit log |

Tests (English texts; the same keys exist in Arabic):
1. `cancel`, `sale`, `{order_number: 20}` → `"cancelled sale #20"`.
2. `update`, `user` "temp1", `{is_active: false}` → `"turned off user temp1"`; `{is_active: true}` → `"turned on user temp1"`.
3. `update`, `user` "temp1", `{password_changed: true}` → `"reset the password of temp1"`.
4. `create`, `user` "cashier" → `"added user cashier"`.
5. `payment`, `debt`, `{customer_name: "أحمد", amount: "250.25"}` → `"received 250.25 from أحمد"`.
6. Unknown action → `"changed {entity} {label}"` (never raw JSON).

Screen: remove the action and record filters; show the newest 200. **Turn off** asks "Turn off temp1? They can no longer log in." Roles show as Owner / Cashier everywhere.

#### 3.7 Settings: one language control, currency warning, restore info (F8, F39, F45, F46, D8, D9)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `currencyNeedsConfirm(oldCode, newCode, salesCount)` | `utils/currencyNeedsConfirm.ts` | old, new, number of sales | `true` when they differ and there is at least one sale | Settings Save |

Tests: ("SYP","USD",18) → `true`; ("SYP","SYP",18) → `false`; ("SYP","USD",0) → `false`.

Screen:
- A Save bar that stays visible at the bottom while changes are unsaved.
- Language lives here only.
- Backup has its own short section: **Back up now**, **Restore**, and the daily copies list (1.9).
- The restore confirmation shows shop name, backup date and counts (1.8). After restore, the login screen shows "Restored to 23/11/2026 15:52."

#### 3.8 Setup, Recovery and Login (F37, F40, F42, F43)

Diagram: when the shop data cannot open.

```mermaid
flowchart TD
  Start["App starts"] --> St{"app_status"}
  St -->|"ready"| Login["Login"]
  St -->|"recovery: corrupt_database"| Rc1["The shop data file is damaged.<br/>Your backups are safe."]
  St -->|"recovery: replacement_interrupted"| Rc2["A restore did not finish.<br/>Try again first."]
  Rc1 --> Opts["1. Try again<br/>2. Restore a daily copy (list with dates)<br/>3. Restore a backup from USB"]
  Rc2 --> Opts
  Opts -->|"Try again"| St
  Opts -->|"daily copy or USB file"| Prep["restore_prepare<br/>shop name · date · counts"]
  Prep --> Own["Owner login from that backup"]
  Own -->|"wrong password"| OwnErr["Message at the field,<br/>try again"]
  Own -->|"ok"| Apply["restore_apply"]
  Apply --> Login2["Login<br/>'Restored to …'"]
```

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `loginProblem(username, password)` | `utils/loginProblem.ts` | typed fields | `'need_username'`, `'need_password'`, or `null` | Login form, before calling Rust |

Tests: ("", "x") → `need_username`; ("owner", "") → `need_password`; (" ", "x") → `need_username`; ("owner", "owner1234") → `null`.

Screen:
- Recovery uses the true reason (1.7) and offers the daily copies (1.9).
- The import preview shows products, sales, debts and staff; everything else folds under **Details**.
- Login errors show at the field.

#### 3.9 Remove the Payments page (F10, D1)

Delete `pages/PaymentsPage.tsx`, its menu item, route and texts. Sale details already list their payments; the customer panel lists debt payments; Reports has the totals. Keep the Rust command for now (it has tests); it can go later.

---

### Step 4: Whole app

#### 4.1 Side menu and reload (F45, F47, F48)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `restorePage(saved, role)` | `utils/restorePage.ts` | page name saved in `sessionStorage`, user role | that page if it exists and the role may open it; otherwise `'sales'` | app start after reload |

Tests: ("reports", owner) → `"reports"`; ("users", cashier) → `"sales"`; ("payments", owner) → `"sales"` (page removed); (null, owner) → `"sales"`.

Screen: the side menu always shows names (it may collapse only on small windows, behind a labeled Menu button). The top bar shows the user name and the role name. The language switch leaves the top bar.

#### 4.2 Messages (F49, D12)

Screen only:
- Errors: at the field when there is a field; otherwise a red banner at the top of the page that stays until closed.
- Warnings (cash not in a drawer, prices changed): a yellow banner at the top of the page.
- Popups only for things that happened off screen (backup saved to …). One at a time, top centre, at least 6 seconds.
- Remove success popups after saves whose result is visible on the page.

#### 4.3 One date format and one date picker (F29, F50)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `formatDateTime(isoUtc, offsetMinutes)` | `utils/dates.ts` | UTC time, the PC's offset | `"23/11/2026 15:54"` | every screen |
| `formatDay(isoUtc, offsetMinutes)` | same | | `"23/11/2026"` | lists, report headers |
| `parseRange(from, to)` | same | two `{d, m, y}` picks | `{ok:{from, to}}` or `{error: 'incomplete'}` / `{error: 'from_after_to'}` | History and Reports custom range |

Tests: (`"2026-11-23T12:54:00Z"`, +180) → `"23/11/2026 15:54"`; just before midnight UTC with +180 → next day; `parseRange(23/11/2026, 22/11/2026)` → `from_after_to`; a missing month → `incomplete`; the same day twice → ok.

Screen: replace the typed date segments with three dropdowns (day, month name in the shop language, year). Check only when all three are picked.

#### 4.4 Empty states (F33, F51)

| Function | File | In | Out | Used by |
|---|---|---|---|---|
| `emptyText(page, filterOn, role)` | `utils/emptyText.ts` | page, is a search or filter on, role | a text key | every list |

Tests: ("sales", false, cashier) → `empty.salesNone`; ("sales", true, …) → `empty.noMatch`; ("products", false, cashier) → `empty.productsAskOwner`; ("products", false, owner) → `empty.productsAddFirst`; ("history", false, …) → `empty.historyNone`.

#### 4.5 English sweep (F36, F44, F52)

- Every form uses `noValidate` and the app's own messages, so the browser never shows its English text.
- Translate: role names, report period names, the month names in the date picker, every label on the close-out and statement screens.
- Native file dialogs get an Arabic title in the Arabic shop (D13).
- Test, `i18n/noRawKeys.test.ts`: every value in `ar.ts` contains no ASCII letters, except an explicit allow-list (`SYP`, `USB`, `PDF`, `Safqa`).

---

### Step 5: Native printing (F53–F60, D11)

**The idea:** Rust builds one **document** (a list of lines) for each printout. React shows that same document on screen. For paper, Rust draws the document into a black-and-white image with proper Arabic letter joining, and sends the image straight to the Windows printer with no dialog. What you see is what prints.

Diagram: printing a receipt.

```mermaid
flowchart TD
  Trig["Trigger:<br/>sale saved with auto-print on,<br/>or Print pressed on screen"] --> Cmd["print_document<br/>{kind: receipt, sale_id, utc_offset}"]
  Cmd --> Doc["Build document in Rust<br/>receipt_doc(sale, shop text, language)"]
  Doc --> Img["render_doc(doc, 80 mm)<br/>576 px wide, Arabic shaping,<br/>right-to-left rows"]
  Img --> Pr{"printer setting"}
  Pr -->|"name empty"| Def["Windows default printer"]
  Pr -->|"name set"| Named["that printer"]
  Def --> Send["print_image: Windows GDI<br/>one page, height = image height<br/>no dialog"]
  Named --> Send
  Send -->|"ok"| Done["printed: true<br/>till is free"]
  Send -->|"printer missing"| E1["Banner: Printer not found.<br/>Sale saved. [Try again] [Settings]"]
  Send -->|"printer error"| E2["Banner: Could not print.<br/>Sale saved. [Try again]"]
  Doc --> Screen["document_get → React DocView<br/>same lines on screen"]
```

Now: `printing.rs` builds fixed-width text (32 characters) for the debt statement and the close-out, with UTC times. Receipts and reports are HTML in `ReceiptPreview.tsx` / `ReportPreview.tsx`, printed by `utils/print.ts` (`window.print()`) with print rules in `index.css`.

#### 5.1 Documents in Rust

```rust
pub struct Doc { pub lines: Vec<Line> }
pub enum Line {
    Text { text: String, align: Align, size: Size, bold: bool }, // Align: Start/Center/End; Size: Normal/Large
    Row  { label: String, value: String, bold: bool },           // label at the start side, value at the end side
    Rule,                                                        // a dashed line
    Gap,
}
```
New file `src/documents.rs` (one goal: build documents). Labels come from a small Rust text table in the shop's language (`ar`/`en`). Money uses grouping and two decimals ("4,000.00"). Times use `utc_offset_minutes` sent by React (the clock is outside world).

| Function | In | Out | Used by |
|---|---|---|---|
| `receipt_doc(sale, shop, lang, offset)` | sale details incl. lines, payments, `cash_received`, `change`, cashier name, customer | Doc | `document_get`, `print_document` |
| `closeout_doc(session, names, shop, lang, offset)` | closed session, user names | Doc | same |
| `statement_doc(customer ledger, shop, lang, offset)` | customer's debts and payments | Doc | same |
| `report_doc(report, shop, lang)` | report reply (with `split` from 1.2) | Doc | same |

Tests, `tests/documents.rs` (English shop "Test Shop", header "Welcome", footer "Thank you", offset +180):
1. Receipt for sale #4: Soap (Bar) × 1 at 4000.00, cash received 5000.01 → lines, in order:
   `Text "Test Shop" Center Large bold` · `Text "Welcome" Center` · `Row "Order" "#4"` · `Row "Date" "23/11/2026 15:54"` · `Row "Cashier" "cashier"` · `Rule` · `Row "Soap (Bar) × 1" "4,000.00"` · `Rule` · `Row "Total" "4,000.00" bold` · `Row "Cash received" "5,000.01"` · `Row "Change" "1,000.01"` · `Rule` · `Text "Thank you" Center`.
2. Same sale in an Arabic shop → labels `"المجموع"`, `"المبلغ المستلم"`, `"الباقي"`; numbers the same.
3. Pay-later sale for محمد 2500.00 → rows `"Paid" "0.00"`, `"Owed by محمد" "2,500.00"`; no cash rows.
4. Close-out: start 50,000.00, cash sales 21,250.25, debt cash 1,250.25, cash in 20,000.00, cash out 15,000.00 → `Row "Should have" "77,500.50"`, counted 76,500.50 → `Row "Difference" "-1,000.00" bold`; opened/closed by show **names**.
5. Statement for أحمد with 2 debts and 2 payments → all four entries, then `Row "Owes now" …`, local times.
6. Report for the 1.2 example → rows Cash 5,250.25 · Card 4,000.00 · Pay later 5,249.75 · Collected from debts 250.25.

#### 5.2 Draw the document into an image

New file `src/render.rs`. Text shaping and right-to-left order with `cosmic-text` (an exact version pinned in `Cargo.toml`). One bundled Arabic+Latin font, Noto Sans Arabic (Open Font License), in `src-tauri/fonts/`, embedded with `include_bytes!`.

| Function | In | Out | Used by |
|---|---|---|---|
| `render_doc(doc, paper, rtl)` | Doc, `Paper::Mm80` (576 px) or `Paper::Mm58` (384 px), direction | 1-bit image: width fixed, height = content | `print_document` |

Tests, `#[cfg(test)]` in `render.rs` (images are measured, not compared pixel by pixel):
1. Any doc at 80 mm → width 576; at 58 mm → width 384.
2. Height grows by one line height per extra `Text` line.
3. RTL, `Text "شكراً لكم" End` → all black pixels in the right half.
4. RTL, `Row "المجموع" "4,000.00"` → the label's ink on the right, the value's ink on the left.
5. A name longer than the width wraps onto a second line; nothing is drawn outside the width.

#### 5.3 Send it to a Windows printer, without a dialog

New file `src/printer.rs`. The printer is outside world, so it sits behind a small trait:

```rust
pub trait PrinterPort {
    fn list(&self) -> Result<Vec<PrinterInfo>>;               // {name, is_default}
    fn print(&self, printer: Option<&str>, image: &Image) -> Result<()>;
}
```
- Windows: `WinPrinter` uses GDI through `windows-sys` (features `Win32_Graphics_Gdi`, `Win32_Graphics_Printing`): `EnumPrintersW` for the list; `CreateDCW` → `StartDocW` → `StartPage` → `StretchDIBits` (image scaled to the printable width) → `EndPage` → `EndDoc`. The page length is set to the image height so a receipt is one strip.
- Debug builds only: if `SAFQA_PRINT_FILE` is set, its value goes into `DOCINFOW.lpszOutput`, so "Microsoft Print to PDF" writes that file with no dialog (for the hand check in 5.5).
- Other systems: a `NoPrinter` that returns `print_unsupported`, until the Linux work adds CUPS.
- Tests use a `FakePrinter` that records what it got.

Errors: `printer_missing` (named printer not found, or no default), `print_failed`.

Tests, `tests/printing.rs` (via `FakePrinter`):
1. `print_document(receipt #4)` → the fake got one image, 576 px wide.
2. Setting `paper_width = "58"` → 384 px.
3. Setting `printer_name = "Receipt"` → the fake got `Some("Receipt")`; empty → `None` (default printer).
4. Fake returns "missing" → command error `printer_missing`; the sale is untouched.
5. `print_document` for a sale that does not exist → `not_found`.

#### 5.4 Commands, settings and screens

New commands (added to `command_names.rs`, `dto.rs`, `contracts.ts`):
- `printers_list` → `[{name, is_default}]` (owner).
- `document_get {kind, id?, preset?/from?/to?, utc_offset_minutes}` → Doc (for the screen).
- `print_document {same}` → `{printed: true}` or an error.

New settings keys (validated in `settings.rs`): `printer_name` (text, empty = Windows default), `paper_width` (`"58"` / `"80"`, default `"80"`).

React:
- New `components/DocView.tsx` draws a Doc as HTML (same lines, same order). It replaces `ReceiptPreview.tsx` and `ReportPreview.tsx`.
- Print buttons call `print_document`. Auto-print calls it once after a saved sale; a failure shows the banner from the diagram, and the sale stays saved.
- Settings gets: printer (dropdown from `printers_list`, first entry "Windows default"), paper width (58 / 80 mm), auto-print, and a **Test print** button.
- Delete `utils/print.ts` and the print rules in `index.css`.

Test, `utils/docText.test.ts` for the one pure React helper `docRows(doc)`: a `Row` becomes `{label, value}` in order; `Rule` becomes a divider; nothing is dropped.

#### 5.5 Hand check

1. Set the printer to **Microsoft Print to PDF** (it is a real Windows printer) and start the debug app with `$env:SAFQA_PRINT_FILE = "$env:TEMP\safqa-print\receipt.pdf"`, so no dialog opens. Print a receipt, a close-out, a statement and a report (change the file name between prints). Each must be one strip, readable Arabic, nothing cut, local times.
2. On the shop's real receipt printer (owner's machine): the same four prints, plus auto-print after a cash sale with no dialog.

---

### Step 6: Second test run on the real window

1. Build the test exe (section 2.5).
2. Make a fresh test folder `%LOCALAPPDATA%\Temp\safqa-cu2\` with `shop\`, `backups\`, `prints\`. Never use the two folders in section 3, rule 8.
3. Start the app only like this:
   ```powershell
   Get-Process Safqa -ErrorAction SilentlyContinue | Stop-Process -Force
   $env:SAFQA_DATA_DIR = "$env:LOCALAPPDATA\Temp\safqa-cu2\shop"
   Start-Process "C:\Users\abdallah\Desktop\Safqa\frontend\src-tauri\target\x86_64-pc-windows-msvc\debug\Safqa.exe"
   ```
4. Testers run one after another on the same shop, each building on the last one's data. They drive the real window by computer use and change no code:
   1. **auth:** create shop "متجر صفقة" (Arabic, SYP, owner/owner1234), add cashier/cashier1234 (changes to cashier5678 at first login). Check F36, F43, F44, F47, F48.
   2. **products:** add Rice (1 kg 12000.00, 5 kg 55000.00), Sugar 9500.00, Tea (small 7500.50, large 15000.00), Water (Bottle 2500.00, Pack of 6 13500.00), Soap (Bar 4000.00), Olive oil 85000.00. Check F6, F7, F30, F31, F32, F33.
   3. **selling:** a cashier's day with every pay choice. Check F1, F12, F13, F15–F22, F25, F54–F56.
   4. **drawer:** open, move cash, close 1,000.00 short. Check F11, F14, F23, F57.
   5. **debts:** check F4, F24, F25, F26, F58.
   6. **history and reports:** cancel one cash and one pay-later sale; rebuild the numbers by hand. Check F2, F3, F5, F9, F27, F28, F29, F50, F53, F59, F60.
   7. **settings and backup:** check F8, F38, F39, F40, F41, F45, F46, and recovery F37 (copy `shop\` aside first, cut `safqa.db` to 4096 bytes, then put the copy back).
   8. **look and language:** every screen in Arabic and English, window sizes maximised / 1366×768 / 1024×768 / half-screen, keyboard-only sale. Check F49, F51, F52.
5. Each tester writes `cu-run2/CU-<name>.md` with: results (PASS / FAIL per F-ID), new problems with severity, where a user felt lost, and a handoff of the exact shop state for the next tester.
6. A final `cu-run2/CU-FULL-REPORT.md` lists every F-ID as fixed or not, plus anything new.

**Done when** every F-ID is PASS or has an owner-approved reason.

---

## 8. Files this work touches

| File | Sub-steps |
|---|---|
| new `src-tauri/migrations/0002_cash_received.sql`; `src/migrations.rs` | 1.1 |
| `src/checkout.rs`, `src/dto.rs`, `src/command_names.rs`, `src/sales.rs` | 1.1, 1.4, 5.4 |
| `src/reports.rs` | 1.2 |
| `src/debt_writes.rs` | 1.3 |
| `src/catalog.rs` | 1.5 |
| `src/register.rs`, `src/cancellation.rs`, `src/debt_payments.rs` | 1.6 |
| `src/state.rs`, `src/db.rs` | 1.7 |
| `src/candidate.rs`, `src/restore.rs`, `src/daily_backup.rs` | 1.8, 1.9 |
| `src/setup.rs` | 1.10 |
| new `src/documents.rs`, `src/render.rs`, `src/printer.rs`, `src-tauri/fonts/`; `src/printing.rs` (folded into documents); `src/settings.rs`; `Cargo.toml` | 5 |
| new Rust tests: `cash_tender`, `report_split`, `debt_roles`, `history_search`, `product_names`, `drawer_reasons`, `recovery_reason`, `restore_preview`, `daily_copies`, `documents`, `printing`; `first_open` (+2); `tests/common/mod.rs` (+`sell_cash`) | 1, 5 |
| `frontend/src/api/contracts.ts`, `api/client.ts` | 1, 5 |
| new `utils/payInput.ts`, `drawerNotice.ts`, `categoryChips.ts`, `closeDifference.ts`, `customerNames.ts`, `saleKind.ts`, `cancelConsequence.ts`, `reportLines.ts`, `priceProblem.ts`, `auditSentence.ts`, `currencyNeedsConfirm.ts`, `loginProblem.ts`, `restorePage.ts`, `dates.ts`, `emptyText.ts`, `docText.ts`, each with its test | 2–5 |
| `utils/cartPersistence.ts` (draft keeps typed cash) | 2.4 |
| `pages/SalesPage.tsx`, `RegisterPage.tsx`, `DebtsPage.tsx`, `HistoryPage.tsx`, `ReportsPage.tsx`, `ProductsPage.tsx`, `UsersPage.tsx`, `SettingsPage.tsx`, `SetupPage.tsx`, `RecoveryPage.tsx`, `LoginPage.tsx`; delete `PaymentsPage.tsx` | 2, 3 |
| `components/Layout.tsx`, `Toast.tsx`, `BackupPanel.tsx`, `CandidateSummary.tsx`; new `DocView.tsx`; delete `ReceiptPreview.tsx`, `ReportPreview.tsx` | 3, 4, 5 |
| `i18n/types.ts`, `ar.ts`, `en.ts`; new `i18n/noRawKeys.test.ts` | all |
| delete `utils/print.ts`; print rules in `src/index.css` | 5.4 |

Never change: `migrations/0001_initial.sql`, and the two data folders in section 3, rule 8.

---

## 9. Risks

- **The new database column (1.1):** every backup made before it must still restore and every old shop must still open. Test it with a backup made before the change.
- **Long receipts on roll printers (5.3):** some drivers ignore a custom page length and cut at a fixed length. If the hand check shows this, split the image into pages of the driver's length.
- **Font size (5.2):** the embedded font adds about 0.5 MB to the app. Acceptable.
- **Card with one tap (D2):** a slip of the finger saves a card sale. The owner can cancel it from History. If this happens often, add a short "Undo" on the receipt screen.
- **Folding names (3.2):** only suggests; never joins two customers by itself.
- **Lost replies:** never retry a write under a new reference after an unknown outcome; look it up first (the existing pending banner does this).

---

## 10. Questions for the owner

1. Which receipt printer does the shop have, and is its paper 58 mm or 80 mm? (Default: 80 mm.)
2. Is it OK to remove the Payments page (D1) and to save card sales with one tap (D2)?
3. Should anything in section 4 change before work starts?

---

## 11. Progress log

- [x] 1.1 cash received · 1.2 report split · 1.3 owner-only debts · 1.4 search by customer · 1.5 product names
- [x] 1.6 drawer reasons · 1.7 recovery reason · 1.8 restore info · 1.9 daily copies · 1.10 setup footer
- [x] 2.1 Pay panel · 2.2 drawer notice · 2.3 total always visible · 2.4 keyboard and typed cash · 2.5 product area
- [x] 3.1 Register · 3.2 Debts · 3.3 History · 3.4 Reports · 3.5 Products · 3.6 Users · 3.7 Settings · 3.8 Setup/Recovery/Login · 3.9 remove Payments
- [x] 4.1 menu and reload · 4.2 messages · 4.3 dates · 4.4 empty states · 4.5 English sweep
- [ ] 5.1 documents · 5.2 render · 5.3 Windows printer · 5.4 commands and screens · 5.5 hand check
- [ ] 6 second test run

Log:

- 2026-11-24: Plan written.
- 2026-11-24: 1.1 done. Added cash tender validation, saved change and verified old-backup restore in cash_tender.rs.
- 2026-11-24: 1.2 done. Report `split` {cash, card, other, pay_later} replaces `by_method` (checkout part only), `collections.total` now counts debt collections only; tests in report_split.rs.
- 2026-11-24: 1.3 done. Manual debt creation is owner-only and the three debt role tests pass.
- 2026-11-24: 1.4 done. History search also matches a sale's debt customer name (case-insensitive, one EXISTS in sales.rs, no duplicate rows); 4 tests in history_search.rs.
- 2026-11-24: 1.5 done. Product saves enforce unique names and an 80-character limit, with five passing tests.
- 2026-11-24: 1.6 done. Cancel refunds and debt collections now write their drawer reason in the shop's language (`register::system_reason`); 3 tests in drawer_reasons.rs.
- 2026-11-24: 1.7 done. Damaged databases report corruption and interrupted restores retain their recovery reason.
- 2026-11-24: 1.8 done. `restore_prepare` now always returns the backup date, `shop_name` and counts {products, sales, open_debts, users} in Settings, first open and Recovery; 3 tests in restore_preview.rs.
- 2026-11-24: 1.9 done. Added daily copy listing and restore preparation by filename.
- 2026-11-24: 1.10 done. A new shop's receipt footer is "Thank you" in English and "شكراً لكم" in Arabic; 2 tests in first_open.rs.
- 2026-11-24: 2.1 done. Added the four-choice Pay panel and built `customerNames.ts` for 3.2.
- 2026-11-24: 2.2 done. `drawerNotice` (5 tests) drives a "Drawer closed" banner and the cash notice in the Pay panel; open-drawer form is now one shared `OpenDrawerForm` used by Register and the selling screen.
- 2026-11-24: 2.3 done. Total and Pay stay visible with a fixed cart footer and a bottom bar below 1100 px.
- 2026-11-24: 2.4 done. The cart draft keeps the typed cash (`received`, 2 tests), the Pay panel is a form (Enter saves, Esc closes, focus in the first field), and F2 and keys 1–4 work with hints shown.
- 2026-11-24: 2.5 done. Real category chips wrap, product names show two lines, till buttons are at least 44 px tall, and Clear offers five seconds to undo.
- 2026-11-24: 3.1 done. Close dialog counts from empty with `closeDifference` (4 tests) and a live difference; drawer screens show opener and closer by name (`opened_by_username` / `closed_by_username` via a users JOIN in register.rs, asserted in drawer.rs).
- 2026-11-24: 3.2 done. Added the customer list and ledger, payment refresh, and owner-only debt forms.
- 2026-11-24: 3.3 done. History labels sales with `saleKind` (6 tests with `cancelConsequence`), filters by Cash/Card/Pay later/Part paid, and the cancel prompt says what to give back and whose debt is cleared.
- 2026-11-24: 3.4 done. Reports show large payment totals and translated period names.
- 2026-11-24: 3.5 done. `priceProblem` (6 tests) gives each price its own message; Products is one list (turned-off ones greyed at the bottom with Turn on), per-size switch and filter removed, last size has no × and a note, name errors show at the name box.
- 2026-11-24: 3.6 done. Added plain audit entries, turn-off confirmation, and translated roles.
- 2026-11-24: 3.7 done. `currencyNeedsConfirm` (3 tests) asks before a currency change when sales exist (count = all-time report order_count + cancelled count); sticky Save/Discard bar replaces the success popup; Backup section lists daily copies (one tap restores); the restore confirmation shows shop name, date and counts; the login screen shows "Restored to {date}." once.
- 2026-11-24: 3.8 done. Added daily-copy recovery, restore notices, import details, and inline login errors.
- 2026-11-24: 3.9 done. Payments page, menu item, route and its texts are gone (client function removed, Rust command kept); History's Status and payment filters are merged into one: All · Cash · Card · Pay later · Part paid · Cancelled.
- 2026-11-24: 4.1 done. Added labeled navigation and role-checked page restore on reload.
- 2026-11-24: 4.2 done. Success popups are gone; errors show at the field or in a red page banner, warnings in a yellow one (`Banner.tsx`, `useBanner`), and the one popup left is "Backup saved to …" (top centre, 8 s, `Toast.tsx`).
- 2026-11-24: 4.3 done. Standardized dates and added a shared bilingual range picker.
- 2026-11-24: 4.4 done. `emptyText(page, filterOn, role)` (5 tests) picks every empty list's text; "No matching results" shows only when a search or filter is on, and a cashier's empty Products says to ask the owner.
- 2026-11-24: 4.5 done. Localized form errors, remaining screen text and file dialog titles, and added the Arabic text test.
- 2026-11-24: 5.1 done. `documents.rs` builds receipt, close-out, statement and report documents in ar/en with grouped money and local times (6 tests in documents.rs); the read command `document_get` moved here from 5.4 so the tests can reach them.
- 2026-11-24: 5.2 done. Renderer uses cosmic-text 0.19.0 and Noto Sans Arabic 2.013 Regular and Bold.
- 2026-11-24: 5.3 done. `printer.rs` (PrinterPort, WinPrinter via GDI with no dialog and page slicing, NoPrinter, FakePrinter) sends a rendered document to the printer; the Rust half of 5.4 (`printers_list`, `print_document`, settings `printer_name` and `paper_width`) moved here; 5 tests in printing.rs plus an ignored manual PDF check.
- 2026-11-24: 5.4 done. Switched previews and printing to native documents, added printer settings and test print, and showed custom report dates.
- 2026-11-29: 5.5 PDF check done. Six printouts (cash/later receipts, close-out, statement, report, English receipt) came out readable, RTL and in local time; close-out shows -1,000.00 short.
- 2026-11-29: Print padding and #3 bidi fixed. Padding 24/24/32 px (80 mm) and 16/16/24 px (58 mm); order numbers are isolated in the Arabic statement and the Register drawer reasons.
