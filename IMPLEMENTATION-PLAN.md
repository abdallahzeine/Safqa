# Safqa desktop POS: implementation plan

Revision: 22 November 2026. This is the only plan. The old plan, the old docs, and the Django `backend/` folder have been removed from the project.

Where the truth lives now:

- **Database tables:** `frontend/src-tauri/migrations/0001_initial.sql`.
- **The 48 commands and their inputs and outputs:** `frontend/src-tauri/src/dto.rs` and `command_names.rs` (Rust), mirrored by `frontend/src/api/contracts.ts` (React).
- **The old shop data, for import:** outside the project in `%LOCALAPPDATA%\Safqa-development\20261116T115315Z\`:
  - `legacy-original.sqlite3`: an exact copy of the old `backend/db.sqlite3`
  - `legacy-snapshot.sqlite3`: a consistent snapshot of the same data
  - `legacy-anomalies.json`: the known problems in the old data
  - Never write to these files. Import from a **copy**.

## 0. How we build: test-first, from function contracts

Every step follows the same four moves:

1. **List the functions the step needs.** For each one, write its name, what goes in, **exactly what comes out**, and which other function uses that output. The tables in section 6 are these lists. A function's output is designed so the next function can use it directly.
2. **Write a test for one function before it exists.** The test calls the function with a real input and checks the exact output from the table. It fails because the function is missing or wrong. That is expected.
3. **Write the function until that test passes.** Then write the next test for the same function, or move to the next function in the table.
4. **Wire it in.** Once a function's tests pass, the function that consumes its output can be built on it, test-first in the same way.

Rules:

- Expected outputs come from the spec and worked examples, such as "100.00 sale, 40.00 paid → `"60.00"` remaining". Never compute the expected value the same way the code does.
- Mock only the outside world: Tauri's `invoke`, `localStorage`, file dialogs and the clock. Our own functions are always real.
- Tests never touch real data. Each test makes its own temp folder and fresh shop. The old shop data in `%LOCALAPPDATA%\Safqa-development\` is read-only.
- Keep it simple. This is an offline POS for one shop on one PC: no servers, sync, plugins or frameworks. Small functions with plain inputs and outputs.
- Rust owns the money. React functions make previews only. Rust's totals are the truth.
- Update the progress log in section 10 of this file. Do not create separate handoff documents.

## 1. What the POS does

What the shop needs from the app, in plain English (who does what, when and how), is in [docs/level-understanding.md](docs/level-understanding.md). Every step below serves that.

## 2. Where things stand (22 Nov 2026)

| Part | State |
|---|---|
| Rust `frontend/src-tauri` | ✅ The 48 commands are written and compile. There are **no automated tests**. |
| Database, import, backup, restore | ✅ Built. Checked by hand on disposable copies in the old phase. |
| Rust gaps | ⚠️ An interrupted first setup traps the shop in Recovery. Deleting a used variant can leave a product inconsistent. |
| Frontend | ❌ Still on Django HTTP. `contracts.ts`, `desktopInvoke.ts`, `cartPersistence.ts` and `pendingOperations.ts` exist but nothing uses them. |
| Setup / Recovery / Backup screens | ❌ Missing. |
| Test tooling | ❌ None. |
| Installer | ❌ Not built. |

## 3. How the pieces connect

```mermaid
flowchart LR
  subgraph React["React (frontend/src)"]
    Screens["Pages + Setup/Recovery"] --> Logic["small functions:<br/>money · cart · settings · boot · productForm"]
    Screens --> Rec["recorded.ts<br/>runRecorded / resolvePending"]
    Logic --> Api["api/client.ts"]
    Rec --> Api
    Api --> Invoke["desktopInvoke.ts (Zod)"]
  end
  Invoke -- "invoke(name, args)" --> Cmd["*_commands.rs<br/>JSON in → DTO out"]
  subgraph Rust["Rust (frontend/src-tauri/src)"]
    Cmd --> Svc["checkout · debts · register · catalog · staff · reports"]
    Svc --> Tx["one transaction + audit + receipt"]
  end
  Tx --> DB[("safqa.db")]
```

What stays fixed:

- **Money:** strings such as `"125.50"` on the wire and integer cents inside both Rust and React. No `parseFloat` on money.
- **Session:** `session_id` lives in React memory only. A reload calls `auth_me`. A restart needs a new login.
- **Recorded operations:** `sale_create`, `debt_create`, `debt_payment_create`, `register_open` and `cash_movement_create` carry a UUID `client_reference`. The same request again returns the saved result with `duplicate: true`.

## 4. Test locations and tools

| Side | Where tests go | Run |
|---|---|---|
| Rust | `frontend/src-tauri/tests/*.rs` (integration tests calling the crate's public functions) and `#[cfg(test)] mod tests` inside a file for small private helpers | `cargo test --manifest-path src-tauri/Cargo.toml` |
| Frontend | `name.test.ts(x)` next to the file | `npm test` (Vitest) |

Shared helpers (written once in step 1):

- **Rust `tests/common/mod.rs`:** the `Shop` helper, described in step 2.0.
- **Frontend `src/test/fakeInvoke.ts`:** `vi.mock('@tauri-apps/api/core')`. It provides `fake.reply(command, valueOrFn)`, `fake.fail(command, error)`, `fake.lose(command)` (rejects with a non-error, like a lost reply) and `fake.calls(command)` (the args sent).
- **Frontend `src/test/memoryStorage.ts`:** a `Storage` stand-in, plus a version whose `setItem` throws.

## 5. Known data facts (do not "fix" them)

- Debts 8 and 10 have balances without payment rows. Debt 9 was paid against a cancelled sale.
- Six old sale lines have no variant, and four active products have no sellable variant.
- Empty-password users need an admin reset before they can sign in.
- There is no way back to Django after real desktop sales.

## 6. Work steps

### Step 1: Housekeeping and test tooling

| # | Do | Done when |
|---|---|---|
| 1.1 | Source snapshot | ✅ Done 22 Nov: git commit `b2118f3`. |
| 1.2 | Legacy evidence | ✅ Done 22 Nov. |
| 1.3 | Rust tooling: add `tempfile` to `[dev-dependencies]` and `[profile.test.package."*"] opt-level = 2` (fast Argon2 in tests). Write `tests/common/mod.rs`. The first test is 2.1 test 1. | `cargo test --test first_open` passes. |
| 1.4 | Frontend tooling (Vitest only): `npm i -D vitest`. Add `test: {}` to `vite.config.ts` and `"test": "vitest run"` to `package.json`. Write `src/test/fakeInvoke.ts` and `memoryStorage.ts`. The first test checks that `desktopInvoke('app_status', {input:{}})` returns the faked `{state:'ready', …}`. | `npm test` passes. |

### Step 2: Rust app: main functions and their tests

The Rust app is grouped by the shop stories in [docs/level-understanding.md](docs/level-understanding.md). Each story has:

- a drawing of its main functions: what goes in, what comes out, and which function uses it next
- one test file under `frontend/src-tauri/tests/`
- its tests, in order

**How the tests talk to the app.** Every test uses the `Shop` helper and calls `shop.call("command_name", json!({...}))`. This goes through exactly the same function the desktop window uses (the `*_commands.rs` functions) and returns the same JSON the screens receive. Expected values come from the stories, never from the code.

**Order of work.** Most of these functions already exist. For each test:

1. Write it.
2. Run it.
3. If it is red, fix the function until it is green.

Two functions are new (marked **NEW**), and their tests are red until the function is written.

Only tests that protect sales, money, history or access to the shop are listed. Plain add/edit/delete, lists, search and screen layout are checked in the click-through (step 5).

Work the stories in this order: 2.0 → 2.1 → 2.5 → 2.6 → 2.2 → 2.4 → 2.3 → 2.7 → 2.8 → 2.9 → 2.10.

| Story | Test file | Main functions |
|---|---|---|
| 2.1 First open and login | `first_open.rs` | `Store::startup`, `setup_create`, `auth::login` / `me` / `logout` / `change_password` |
| 2.2 Selling | `selling.rs` | `checkout::sale_create`, `operations::lookup`, `ensure_daily_backup` |
| 2.3 Debts and customer payments | `debts.rs` | `debt_create`, `debt_payment_create`, `debts_outstanding`, `customer_ledger`, `debt_statement`, `debt_update`, `debt_delete` |
| 2.4 The cash drawer | `drawer.rs` | `register::open` / `cash_movement_create` / `current` / `close` / `receipt` |
| 2.5 Products and prices | `products.rs` | `product_save`, `products_list`, `product_set_active`, `variant_delete`, `refresh_product` (NEW) |
| 2.6 Shop settings | `settings.rs` | `settings::get` / `save` |
| 2.7 History and cancelling | `history.rs` | `sales_list`, `sale_cancel` |
| 2.8 Reports | `reports.rs` | `time::resolve`, `sales_report`, `payments_history` |
| 2.9 Staff and the activity log | `staff.rs` | `staff::create` / `update` / `list`, `auth::reset_password`, `audit::list` |
| 2.10 Backup, restore, bring in old data | `backup.rs` | backup create, restore prepare/apply, legacy import prepare/apply |

#### 2.0 The test helper (`tests/common/mod.rs`)

| Helper | Does | Returns |
|---|---|---|
| `Shop::new()` | makes a temp folder, starts the app on it, creates shop "Test" (Arabic, SYP) with owner `owner` / `password1`, and logs in | a ready shop with the owner logged in |
| `shop.call(name, json)` | runs the command exactly as the window would, with the current session | the JSON reply, or the error code |
| `shop.restart()` | closes and re-opens the app on the same folder | the same shop, nobody logged in |
| `shop.add_cashier("sara")` | owner creates cashier `sara` / `password1`, then sara logs in and sets `password2` | — |
| `shop.login("sara", "password2")` | switches the logged-in person | — |
| `shop.product("Tea", [("Small","1.00"), ("Large","2.00")])` | creates a product with sizes | the size IDs |
| `shop.open_drawer("50.00")` | opens the cash drawer | the drawer ID |
| `shop.sell(lines, paid, method, customer)` | one sale with a fresh reference | the sale JSON |

Plus `data_root` (**NEW**, small, in `lib.rs`), which lets the dev app run on a temp folder. No test: running the dev app shows it works.

#### 2.1 First open and login

```mermaid
flowchart LR
  P["data folder"] --> SU["Store::startup(paths)"]
  SU -->|no database| FR["status: first_run"]
  SU -->|database ok| RD["status: ready"]
  SU -->|damaged / half-finished restore| RC["status: recovery"]
  SU -->|half-finished new shop| CAF["close_aborted_fresh (NEW)"] --> FR
  FR --> SC["setup_create(shop name, language,<br/>currency, owner, password)"] --> RD
  RD --> LG["auth::login(username, password)"]
  LG -->|right| AS["AuthSession {session_id, user}"]
  LG -->|wrong| IC["invalid_credentials"]
  AS --> ME["auth::me() → same session after reload"]
  AS --> CP["change_password → new session_id"]
  AS --> LO["logout → session ends"]
```

`first_open.rs`:
1. `setup_create` a second time → `setup_already_completed`, so a live shop is never overwritten.
2. A new-shop setup cut off halfway → after `shop.restart()` the status is **`first_run`**, the half-finished files are kept, and it stays `first_run` on the next start too. *(**NEW** `close_aborted_fresh`; red until written.)*
3. A damaged `safqa.db` → status `recovery`.
4. `auth_change_password {current:"password1", new_password:"password9"}` → a new `session_id`. The old one now gets `stale_session`.

#### 2.2 Selling

```mermaid
flowchart TD
  IN["sale_create(reference, lines[size, qty, expected price],<br/>method, amount paid, customer?, notes?)"] --> DB1["ensure_daily_backup<br/>(first money action of the day)"]
  DB1 --> RT["operations::retry(reference)"]
  RT -->|seen, same request| DUP["saved reply, duplicate: true"]
  RT -->|seen, different request| RC["reference_conflict"]
  RT -->|new| CHK["load sizes + check prices"]
  CHK -->|price differs| PC["price_changed + current prices"]
  CHK -->|size switched off| NS["not_sellable"]
  CHK --> TOT["money: line totals + sale total<br/>paid vs total → paid / partial / debt"]
  TOT -->|unpaid part without a name| VAL["validation"]
  TOT --> ON["next order number"]
  ON --> WR["write: sale + items + payment<br/>+ debt for the rest + drawer cash + log"]
  WR --> SV["operations::save(reference, reply)"]
  SV --> OUT["SaleCreated {sale, duplicate:false, cash_attached}"]
  OUT -. "app closed before the reply" .-> LK["operations::lookup(reference)<br/>→ committed (same sale) or absent"]
```

`selling.rs` (Tea 100.00 and Cake 2.50, drawer open with 0.00):
1. Tea ×1 + Cake ×2, cash, paid 105.00 → `order_number 1`, `total "105.00"`, `status "paid"`, `remaining "0.00"`, `cash_attached true`. The next sale is `order_number 2`.
2. Pay later: Tea, paid 0.00, customer "Ali" → `status "debt"`, `remaining "100.00"`. `debts_list` has Ali with `"100.00"`.
3. Part now: Tea, paid 40.00, customer "Ali" → `status "partial"`, `remaining "60.00"`. Ali's new debt is `"60.00"`.
4. Pay later with no customer name → `validation`, and `sales_list` is unchanged.
5. Paid more than the total → `overpayment`, and nothing is saved. *(Change given back is a screen-only number. The screen sends `amount_paid` as at most the total, never the cash handed over.)*
6. The same sale sent twice (same reference, same request) → the second reply has `duplicate true` and the same sale ID. `sales_list` grows by one only.
7. The cart expects Tea at 90.00 → `price_changed` with Tea `"100.00"`, and nothing is saved.
8. `operation_lookup` for test 1's reference → `committed` with the same sale and `duplicate true`. An unknown reference → `absent`.
9. A cash sale with no drawer open → saved, `cash_attached false`.
10. The first sale of the day leaves one file in `backups/daily/…`. A second sale the same day does not add another.

#### 2.3 Debts and customer payments

```mermaid
flowchart TD
  DC["debt_create(reference, customer, amount, notes?)"] --> D["Debt {open, remaining}"]
  SALE["partial / pay-later sale"] --> D
  D --> DP["debt_payment_create(reference, debt, amount, method)"]
  DP -->|more than owed| OP["overpayment"]
  DP --> UPD["debt remaining ↓<br/>(linked sale: paid ↑, remaining ↓, one mirrored payment)<br/>cash → drawer"]
  UPD --> PD["DebtPaymentCreated {debt, payment, sale?, duplicate}"]
  D --> OUTS["debts_outstanding → per customer: total, count"]
  D --> LED["customer_ledger(name) → debts + payments in date order"]
  LED --> ST["debt_statement(name) → printable text"]
  D --> EU["debt_update (name / notes / amount)"]
  D --> DD["debt_delete (only if never paid)"]
```

`debts.rs`:
1. Manual debts for Ahmad (50.00) and `"ahmad "` (30.00) → `debts_outstanding` shows one line for Ahmad: `"80.00"`, count 2.
2. Receive 20.00 cash from Ahmad's 50.00 debt → `remaining_balance "30.00"`. The drawer's `debt_cash_total` is `"20.00"`.
3. Receive 40.00 on a 30.00 balance → `overpayment`.
4. Pay off the full balance → `status "paid"`, and the debt leaves the outstanding list.
5. From a sale: Tea 100.00 paid 40.00 by Ali, then receive 20.00 → Ali's debt is `"40.00"`, the sale shows `amount_paid "60.00"` and `remaining "40.00"`, and today's report `collections.total` is `"60.00"`, not `"80.00"`.
6. Deleting a debt that has a payment → `protected_history`.
7. The same payment sent twice (same reference) → `duplicate true`, and the balance moves once.

#### 2.4 The cash drawer

```mermaid
flowchart LR
  OP["register::open(reference, starting cash, note?)"] --> S["open drawer"]
  S --> MV["cash_movement_create(reference, drawer, cash_in / cash_out, amount, reason)"]
  SALES["cash sales, cash debt payments,<br/>cash refunds"] --> S
  S --> CUR["register::current → drawer + summary<br/>(expected = start + cash sales + cash debt payments + in − out)"]
  S --> CL["register::close(drawer, counted, note?)"]
  CL --> CS["closed drawer: expected, counted, difference"]
  CS --> RC["register::receipt(drawer) → printable close-out"]
```

`drawer.rs`:
1. Opening a second drawer while one is open → `register_already_open`.
2. A full day: start 50.00, cash sale 100.00, card sale 30.00, cash debt payment 20.00, in 10.00, out 5.00 → `expected "175.00"`. Close with a count of 170.00 → `difference "-5.00"`, status closed.

#### 2.5 Products and prices

```mermaid
flowchart TD
  PS["product_save(id?, name, category, on/off,<br/>sizes[id?, name, price, on/off])"] -->|all in one go| P["Product {sizes in order, price = first active size}"]
  PS -->|a sold size left out| PH["protected_history + size IDs<br/>(nothing changed)"]
  P --> PL["products_list(filter) → products with sizes"]
  P --> SA["product_set_active(id, on/off)"]
  P --> VD["variant_delete(size, force)"]
  VD -->|never sold| DEL["deleted"]
  VD -->|sold, force| HID["hidden (switched off)"]
  HID --> RP["refresh_product (NEW)<br/>price = first active size;<br/>no active size → product off"]
```

`products.rs`:
1. Sell Large at 2.00, then change Large to 2.50 → a new sale of Large costs 2.50, and the older sale still shows 2.00.
2. Leave out a size that was sold, and rename in the same save → `protected_history` with that size's ID, and the name is **not** changed.
3. Hide the sold size Small (`variant_delete force`) → `deactivated true`. Tea's price becomes `"2.00"`. *(red until **NEW** `refresh_product`)*
4. Hide every size of Tea after selling each → Tea is switched off. *(red until **NEW** `refresh_product`)*

#### 2.6 Shop settings

`settings.rs`:
1. Save `{shop_name:"Corner Shop"}` → the name changes, and every other key, including `paper_width`, is unchanged.

#### 2.7 History and cancelling

```mermaid
flowchart LR
  SL["sales_list(search, date range, method, status, cancelled?)"] --> L["sales newest first,<br/>with items and payments"]
  CA["sale_cancel(sale) — owner only"] --> C1{"cash was taken?"}
  C1 -->|yes, drawer open| R["cash_out in today's drawer = all cash taken<br/>debt from the sale → cancelled, 0.00"]
  C1 -->|yes, no drawer| RR["register_required (nothing changes)"]
  C1 -->|no| NC["just marked cancelled"]
  R --> OUT["sale marked cancelled,<br/>its totals kept for history"]
  NC --> OUT
```

`history.rs`:
1. The owner cancels a 100.00 cash sale with the drawer open → `is_cancelled true`. The drawer has a `cash_out` of `"100.00"`. The sale still shows total `"100.00"`.
2. The worked example: Tea 100.00, paid 40.00 by Ali, later 20.00 collected, both cash. Close the drawer, open a new one, cancel → the new drawer has one `cash_out` of `"60.00"`, Ali's debt is `cancelled` and `"0.00"`, and the sale keeps `100.00 / 60.00 / 40.00`.
3. Cancel a card sale → no drawer movement.
4. Cancel the same sale again → `duplicate true`, and no second refund.
5. Cancel a cash sale with no drawer open → `register_required`, and the sale is unchanged.
6. A cashier cancelling → `forbidden`.

#### 2.8 Reports

```mermaid
flowchart LR
  PER["period: today / this_week / this_month / from–to"] --> TR["time::resolve(period, now)<br/>→ start and end in shop time (Damascus)"]
  TR --> SR["sales_report → totals, orders, average,<br/>by method, by status, best sellers,<br/>collections, manual debts, cancelled"]
  TR --> PH["payments_history(method?) → every payment once"]
```

`reports.rs`:
1. Today with a 100.00 cash sale and a 50.00 card sale → `total_sales "150.00"`, `order_count 2`, `average_order "75.00"`, `by_method {cash:"100.00", card:"50.00"}`.
2. Add a cancelled 30.00 sale → totals unchanged. `cancelled {count:1, total:"30.00"}`.
3. A day with no sales → every total is `"0.00"`, `order_count 0`, and no crash.
4. `from_date` and `to_date` on the same day → that day's sales are included.
5. Sale paid 40.00 plus a 20.00 debt collection on it → `payments_history` lists each payment once (two rows: 40.00 and 20.00).

#### 2.9 Staff and the activity log

```mermaid
flowchart LR
  UC["staff::create(username, password, role)"] --> U["user (must change password)"]
  U --> FL["first login → change_password"]
  UU["staff::update(user, role?, on/off?)"] -->|self off| SD["self_deactivation"]
  UU -->|last owner removed| LA["last_admin"]
  RS["auth::reset_password(user, new)"] --> U
  AL["audit::list(filter) → who did what, when"]
```

`staff.rs`:
1. The owner switching themself off → `self_deactivation`.
2. Changing the only owner to cashier → `last_admin`.

#### 2.10 Backup, restore and bringing in old data

```mermaid
flowchart TD
  BK["backup create → chosen file path"] --> BF["verified backup file + sha256"]
  RSP["restore prepare (backup file)"] --> CAND["candidate: backup date, counts"]
  CAND --> RSA["restore apply (owner name + password)"] --> NEW["status ready, new dataset,<br/>everyone logs in again"]
  CAND --> DIS["candidate_discard"]
  IMP["import prepare (copy of old shop DB)"] --> IC["candidate: counts + known warnings"]
  IC --> IMA["import apply (old owner name + password)"] --> NEW
  DAILY["ensure_daily_backup<br/>(first money action each day)"] --> DF["backups/daily/... keep 14"]
```

`backup.rs`:
1. Back up to a temp path, sell one item, restore the backup → status `ready`, the sale is gone from `sales_list`, and the old session gets `unauthenticated`.
2. Restore a file that is not a Safqa backup → `invalid_backup`, and nothing changes.

#### 2.11 Configuration (no test)
- In `tauri.conf.json`, add `"mainBinaryName": "Safqa"` and `bundle.icon: ["icons/icon.ico"]`. Done when `npm run desktop:check` passes.

### Step 3: Frontend functions

Build these in the order of the tables. Each later function uses the outputs of the earlier ones. Functions marked *no test* are still built as listed. They are simple and checked in the click-through.

```mermaid
flowchart TD
  PM["parseMoney(text) → cents|null"] --> LT["lineTotal(priceWire, qty) → cents"]
  WC["wireToCents(wire) → cents"] --> LT
  LT --> CT["cartTotal(lines) → cents"]
  CT --> CS["checkoutStatus(total, paid) → 'paid'|'partial'|'debt'"]
  PM --> CS
  CS --> BSI["buildSaleInput(lines, draft, ref) → sale_create input"]
  FW["formatWire(cents) → '12.50'"] --> BSI
  BSI --> RR["runRecorded('sale_create', input) → {sale, duplicate, cash_attached}"]
  RR --> API["api.createSale → desktopInvoke"]
  RR -->|price_changed| APC["applyPriceChanges(lines, variants) → lines"]
  APC --> CT
  RR -->|outcome_unknown| RP["resolvePending() → committed | absent"]
  RR --> CR["checkoutResult(reply, settings) → {receipt, shouldPrint, note}"]
  RS["readShopSettings(list) → ShopSettings"] --> CR
```

#### 3.1 Money: `src/utils/money.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `parseMoney(text)` | what the user typed | integer cents, or `null` if invalid, negative, more than 2 decimals or above 999 999 999 999 cents | `checkoutStatus`, debt/register forms |
| `wireToCents(wire)` | `"125.50"` (Rust format, may be negative) | `12550` | `lineTotal`, displays |
| `formatWire(cents)` | `1250` | `"12.50"` (negative gives `"-5.00"`) | `buildSaleInput`, every money field sent to Rust |
| `lineTotal(priceWire, qty)` | `"2.50"`, `3` | `750` | `cartTotal` |
| `sumCents(list)` | `[100, 250]` | `350` | `cartTotal`, reports |

Tests, each written before the function (`sumCents`: no test):
- `parseMoney`: `'12'`→`1200`, `'12.5'`→`1250`, `'.5'`→`50`, `'1.234'`→`null`, `'abc'`→`null`, `'-1'`→`null`, `''`→`null`, `'9999999999.99'`→`999999999999`, `'10000000000.00'`→`null`
- `wireToCents`: `'125.50'`→`12550`, `'-5.00'`→`-500`
- `formatWire`: `30`→`'0.30'`, `-500`→`'-5.00'`, `0`→`'0.00'`
- `lineTotal`: `('2.50',3)`→`750`

#### 3.2 Cart and checkout: `src/utils/checkout.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `cartTotal(lines)` | cart lines `{variant, quantity, expected_unit_price, …}` | total cents | SalesPage display, `checkoutStatus` |
| `checkoutStatus(totalCents, paidCents)` | cents | `'paid'` if paid = total, `'partial'` if 0 < paid < total, `'debt'` if paid = 0, `'overpaid'` if paid > total | SalesPage (customer-name requirement, button state) |
| `buildSaleInput(lines, draft, reference)` | cart lines, checkout draft, UUID | exact `sale_create` input: `{client_reference, lines:[{variant, quantity, expected_unit_price}] sorted by variant, method, amount_paid, customer_name?, notes?}`, with outer spaces trimmed and empty optional fields left out | `runRecorded` |
| `applyPriceChanges(lines, variants)` | cart lines, `price_changed.details.variants` | new lines with the updated `expected_unit_price`; lines for variants no longer sellable are marked `unavailable:true` | SalesPage after `price_changed` |
| `checkoutResult(reply, settings, fromLookup)` | `sale_create` reply or recovered result, `ShopSettings`, whether it came from lookup | `{sale, shouldPrint, note}`. `shouldPrint` is true only if `settings.autoPrint && !reply.duplicate && !fromLookup`. `note` is `'outside_shift'` when `cash_attached === false`. | SalesPage |

Tests (`applyPriceChanges`: no test):
- `cartTotal`: Tea `"100.00"`×1 plus Cake `"2.50"`×3 → `10750`
- `checkoutStatus`: `(10000,10000)`→`'paid'`, `(10000,4000)`→`'partial'`, `(10000,0)`→`'debt'`, `(10000,12000)`→`'overpaid'`
- `buildSaleInput`: lines for variants 7 and 3 → sorted `[3,7]`; paid `"40"` → `amount_paid:"40.00"`; customer `"  Ali "` → `"Ali"`; empty notes → no `notes` key
- `checkoutResult`: auto-print on with `duplicate:false` → `shouldPrint:true`; `duplicate:true` → `false`; `fromLookup` → `false`; `cash_attached:false` → `note:'outside_shift'`

#### 3.3 API client: `src/api/client.ts` (rewrite)

| Function | Input | Output | Used by |
|---|---|---|---|
| `setSession(id)` / `clearSession()` / `currentSession()` | session ID | the stored ID, or `null` | AuthContext, `authed` |
| `authed(name, input)` | command name, input | the result of `desktopInvoke(name, {request:{session_id, input}})`. With no session it throws code `unauthenticated` without calling `invoke`. | every `api.*` business method |
| `apiErrorCode(err)` | anything thrown | a backend `code`, or `'outcome_unknown'` / `'invalid_response'` / `'invalid_request'` | `runRecorded`, `errorMessage`, AuthContext |
| `errorMessage(err, t)` | error, translations | `t.errors[code]`, falling back to `t.errors.internal` | every page |
| `onSignedOut(fn)` | callback | registers it; it is called once when a reply is `unauthenticated` or `stale_session` | AuthContext |
| `parseAuditDetails(text)` | audit `details` JSON text | an object, or `null` if the JSON is invalid | UsersPage audit tab |
| `api.*` methods | page arguments | the parsed command output (map below) | pages |

Test (the rest: no test, because every screen breaks at once if they are wrong):
- `fake.lose('sale_create')` → `apiErrorCode` is `'outcome_unknown'`. The "save each sale once" logic depends on this.

Method map (old method → command → change for the page):

| Old | Command | Change |
|---|---|---|
| `login` / `me` / `logout` | `auth_login` / `auth_me` / `auth_logout` | Returns `{session_id, user}`. The token is gone. |
| `changePassword` | `auth_change_password {current,new_password}` | Returns a new session. |
| `listPosUsers` / `createPosUser` / `updatePosUser` | `users_list` / `user_create` / `user_update` | Update has no password. |
| `resetPassword` | `auth_reset_password {user_id,new_password}` | Returns `{user, reauthenticate}`. Log out if true. |
| `allAudit` | `audit_list` | `details` is text, so use `parseAuditDetails`. |
| `allProducts` / `allVariants` | `products_list` / `variants_list` | Not paged. |
| create/update product/variant, `deleteVariant(id,false)` | **`product_save`** | One full form (`buildProductSave`). |
| quick toggle | `product_set_active` | |
| `deleteProduct` / `deleteVariant(id,true)` | `product_delete` / `variant_delete` | Return `{id, deleted, deactivated}`. |
| `settingsMap` / `shopName` / `updateSetting` ×6 | `settings_get` / `settings_save` | Use `readShopSettings` and `settingsChanges`. |
| `allSales` / `cancelSale` | `sales_list` / `sale_cancel` | Cancel returns `{sale, duplicate}`. |
| `createSale` | `sale_create` (via `runRecorded`) | The input comes from `buildSaleInput`. |
| debts list/get/update/delete | `debts_list` / `debt_get` / `debt_update` / `debt_delete` | |
| `createDebt` / `createDebtPayment` | `debt_create` / `debt_payment_create` (via `runRecorded`) | The payment method is required. |
| outstanding / history / statement | `debts_outstanding` / `customer_ledger` / `debt_statement` | |
| `getUnifiedPayments` | `payments_history` | |
| register reads | `register_current` / `register_sessions` / `register_movements` / `register_receipt` | |
| `openRegister` / `createCashMovement` | `register_open` / `cash_movement_create` (via `runRecorded`) | The movement needs `session`. |
| `closeRegister` | `register_close` | |
| `getSalesReport` | `sales_report` | Adds `collections` and `manual_debts`. |

#### 3.4 Recorded operations: `src/api/recorded.ts`

Built on the existing `utils/pendingOperations.ts`.

| Function | Input | Output | Used by |
|---|---|---|---|
| `createRecorder(owner, storage)` | `{dataset_epoch, user_id}`, storage getter | a recorder with the four methods below, plus `durability: 'persisted' \| 'memory-only'` | AuthContext after login |
| `recorder.run(command, input)` | one of the 5 recorded commands, an input that already has `client_reference` | the command's result. It saves the request **before** sending and removes it on a reply or a known rejection. On `outcome_unknown` or `invalid_response` it **keeps** the request and rethrows. | SalesPage, DebtsPage, RegisterPage |
| `recorder.resolve()` | — | `Array<{state:'committed', command, result} \| {state:'absent', operation} \| {state:'error', operation}>`. Committed entries are removed. | the pending banner after login and after an unknown outcome |
| `recorder.retrySame(operation)` | a stored operation | the same as `run`, with **identical** input and reference | the banner's "retry" button |
| `recorder.discard(reference)` | reference | `true` if removed | the banner's "discard" button |

Tests:
1. `run` success returns the result, and `resolve()` then returns `[]`
2. while `invoke` is still waiting, the storage already contains the request
3. `fake.fail('sale_create', price_changed)` → rethrown, and nothing stays stored
4. `fake.lose('sale_create')` → throws `outcome_unknown`, and the request stays stored
5. stored request plus lookup `committed` → `resolve()` gives `[{state:'committed', …}]`, and storage is empty
6. stored request plus lookup `absent` → `[{state:'absent', operation}]`, and the request stays
7. `retrySame` sends exactly the same input object (deep-equal) and reference

#### 3.5 Shop settings: `src/settings/shopSettings.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `readShopSettings(list)` | `settings_get` result | `{shopName, language, currency, receiptHeader, receiptFooter, autoPrint}` with fallbacks applied | `ShopSettingsProvider`, `checkoutResult`, `formatMoney` |
| `settingsChanges(before, form)` | the current `ShopSettings`, the edited form | only the changed keys in Rust names (`{shop_name?, language?, currency?, receipt_header?, receipt_footer?, auto_print?: '0'\|'1'}`) | `api.saveSettings` from SettingsPage |
| `pickLanguage(local, settings)` | saved local choice, or null; settings, or null | `'ar' \| 'en'`: the local choice wins, then the settings, then `'ar'` | LanguageContext |

No tests. These are simple and visible on the Settings page.

`ShopSettingsProvider` (thin) loads `settings_get` after login and exposes `{settings, loaded, failed, reload}`. Checkout is disabled while `!loaded`.

#### 3.6 Boot and auth: `src/auth/bootScreen.ts`, `AuthContext.tsx`

| Function | Input | Output | Used by |
|---|---|---|---|
| `bootScreen(status, user)` | `app_status` result, the user or null | `'setup' \| 'recovery' \| 'login' \| 'force-change' \| 'app'` | `App.tsx` |
| `recoveryMessageKey(reason)` | recovery reason | i18n key such as `'recovery.corrupt_database'` | RecoveryPage |

No tests. Each branch is seen in the click-through.

Then wire `AuthContext.tsx`:
- Mount calls `app_status`, then `auth_me`.
- `login`, `logout` and `changePassword` go through `api`.
- `onSignedOut` sends the user to login.
- Remove `safqa_user` and the tokens.

`App.tsx` renders from `bootScreen`. `Layout.tsx` uses `user.is_admin`.

```mermaid
flowchart TD
  Start([Window opens]) --> S[app_status]
  S --> B{bootScreen}
  B -->|setup| Setup[SetupPage] --> S
  B -->|recovery| Rec[RecoveryPage] --> S
  B -->|login| Login[LoginPage] -->|auth_login| B
  B -->|force-change| Change[change password → new session] --> B
  B -->|app| Load[ShopSettingsProvider + cart + recorder]
  Load --> R{recorder.resolve}
  R -->|committed/absent| Banner[pending banner]
  R -->|none| Pages
  Banner --> Pages
  Pages -->|logout / restore| S
```

#### 3.7 Cart per cashier: `src/utils/cartStore.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `CartProvider({owner})` + `useCart()` | `{dataset_epoch, user_id}` | `{lines, draft, add, setQty, remove, clear, persistWarning}` loaded from and saved to `safqa.cart.v2:<epoch>:<user>` (existing `createCartPersistence`) | SalesPage |

Tests (call `createCartPersistence` directly, with memory storage):
1. Owner A saves 2 lines. Loading as owner B gives no lines.
2. Loading as owner A again gives the 2 lines back.

Then remove the old `safqa.cart` and `safqa.checkout_draft` keys, and the logout `clearCart` effect.

#### 3.8 Product form: `src/utils/productForm.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `formFromProduct(product)` | `products_list` item | an editable form `{id, name, category, is_active, variants:[{id, name, price, is_active}]}` | ProductsPage |
| `buildProductSave(form)` | the form | the exact `product_save` input: names trimmed, prices through `parseMoney` → `formatWire`, variants in form order. It returns `{errors}` instead if a name is empty, a price is invalid, there are no variants, or the product is active with no active variant. | ProductsPage Save |
| `mergeProtected(form, reloaded, ids)` | the unsaved form, the product reloaded after `variant_delete(force)`, the protected IDs | the same form with those variants added back (or kept) with their IDs and `is_active:false`. All other edits are kept. | ProductsPage after `protected_history` |

Test (`formFromProduct`, `buildProductSave`: no test):
- `mergeProtected`: the form renamed "Tea2" with variant 5 removed, reloaded product has variant 5 inactive → the form still says "Tea2" and holds variant 5 with `is_active:false`

#### 3.9 Setup form: `src/utils/setupForm.ts`

| Function | Input | Output | Used by |
|---|---|---|---|
| `validateNewShop(form)` | `{shopName, language, currency, username, password, confirm}` | `{ok:true, input}` (the exact `setup_create` input) or `{ok:false, errors}` | SetupPage |

No test. It is a one-time screen, seen in the click-through.

### Step 4: Screens

Screens only arrange the functions above. There are no screen tests. Each screen is checked with `npm run build` and the click-through (step 5).

**4.1 SalesPage:**
- Pay sends `buildSaleInput` through `recorder.run`.
- On `price_changed`: update the cart with `applyPriceChanges` and show "prices changed". The next Pay uses a new reference.
- On a lost reply: show "checking…" and call `recorder.resolve()`.
- Print only when `checkoutResult` says so.
- Pay is disabled until settings are loaded.

**4.2 ProductsPage:**
- Save sends `buildProductSave`.
- On `protected_history`, ask the owner. On yes: `variant_delete(force)` → `products_list` → show `mergeProtected`. On no: send nothing and keep the edits.

**4.3 SetupPage and RecoveryPage:**
- Setup:
  - a new shop is checked with `validateNewShop`, then `setup_create`
  - import: `import_prepare` → show counts and warnings → `import_apply`, or `candidate_discard` on cancel
- Recovery:
  - show the `recoveryMessageKey` text
  - *Try again* sends `recovery_retry`
  - *Restore*: `restore_prepare` → show the date, or "unknown" → `restore_apply`

**4.4 Rewire the thin pages** to `api`, `recorder` and the functions:

| Page | Uses |
|---|---|
| `HistoryPage.tsx` | `api.allSales`, `api.cancelSale`, `errorMessage` |
| `DebtsPage.tsx` | `recorder.run('debt_create' / 'debt_payment_create')`, `parseMoney`, `errorMessage` |
| `RegisterPage.tsx` | `recorder.run('register_open' / 'cash_movement_create')`, `api.closeRegister`, `parseMoney` |
| `PaymentsPage.tsx`, `ReportsPage.tsx` | `api.*`, `wireToCents`, `formatMoney` |
| `SettingsPage.tsx` | `readShopSettings`, `settingsChanges`, `api.saveSettings`, `<BackupPanel/>` |
| `UsersPage.tsx` | `api.*`, `parseAuditDetails`, `errorMessage` |
| `LoginPage.tsx` | `auth.login`, `auth.changePassword` |
| `components/BackupPanel.tsx` | `backup_create`, `restore_prepare` / `restore_apply` with `session_id` |

**4.5 Remove Django from the frontend.** Delete the `/api` proxy in `vite.config.ts` (keep `strictPort` 5173). Done when `grep -rnE "fetch\(|/api|Token |Authorization|getAuthToken|res\.token|safqa_token" frontend/src frontend/vite.config.ts` is empty and the app runs with Python stopped.

**4.6 Translations.** Add `setup.*`, `recovery.*`, `backup.*`, `pending.*` and `errors.*` (one per error code plus `outcome_unknown`, `invalid_response` and `invalid_request`) to `i18n/types.ts`, `ar.ts` and `en.ts`. `tsc` makes sure both languages have every key.

### Step 5: Click-through on the real window

Tests cannot check the real window, native dialogs or Windows behavior. Run `npm run desktop:dev` with `SAFQA_DATA_DIR` pointing at an empty temp folder. On first launch, choose **Import** and pick a **copy** of `legacy-original.sqlite3`.

- [ ] A second launch focuses the open window.
- [ ] Reload keeps you logged in. A restart shows login.
- [ ] Native dialogs: import, backup save, restore.
- [ ] A full shop day: open the shift, cash/card/partial/debt sales, a collection, cash in/out, close. Totals match the reports.
- [ ] Kill the app right after Pay, then restart. There is one sale.
- [ ] Backup → sell → restore. The sale is gone and you log in again.
- [ ] A truncated `safqa.db` copy opens Recovery, and restore works.
- [ ] With no printer, everything still works.
- [ ] Arabic RTL and English look right.

### Step 6: Installer and switch-over

1. `npm run desktop:build` → `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/Safqa_0.1.0_x64-setup.exe`. Record its size. It is not signed.
2. On a clean PC or VM, offline:
   - [ ] It installs without WebView2 present.
   - [ ] It runs without Python or Node.
   - [ ] An Arabic Windows user name works.
   - [ ] Upgrading keeps the data.
   - [ ] After uninstall and reinstall, record what happened to the data.
3. New `RUNBOOK.md` at the project root (one page, for the shop): install, data location, USB backup, restore, what the Recovery screen means, the don'ts.
4. Switch-over day:
   1. Install Safqa on the shop PC.
   2. Choose **Import** and pick a copy of the old shop database. If the old Django app was used after 22 Nov 2026, use a fresh copy of its `db.sqlite3` taken with the old app closed. Otherwise use `legacy-original.sqlite3`.
   3. Check the counts and warnings, and log in as the owner.
   4. Back up to USB.
   5. Only the desktop app sells from then on.

## 7. Commands (from `frontend/`)

| Purpose | Command |
|---|---|
| All Rust tests / one file | `cargo test --manifest-path src-tauri/Cargo.toml` / `… --test money_rules` |
| Frontend tests (once / watch) | `npm test` / `npx vitest` |
| Rust compile check | `npm run desktop:check` |
| Build + types / lint | `npm run build` / `npm run lint` |
| Dev app on a temp folder | `$env:SAFQA_DATA_DIR="$env:TEMP\safqa-dev1"; npm run desktop:dev` |
| Installer | `npm run desktop:build` |

## 8. Files you will touch

| File | Step |
|---|---|
| `src-tauri/Cargo.toml`, new `src-tauri/tests/common/mod.rs`, `tests/*.rs` | 1.3, 2 |
| `src-tauri/src/lib.rs`, `state.rs`, `maintenance.rs`, `catalog.rs`, plus any function a red test points at | 2 |
| `src-tauri/tauri.conf.json` | 2.11 |
| `package.json`, `vite.config.ts`, new `src/test/fakeInvoke.ts`, `memoryStorage.ts` | 1.4, 4.5 |
| new `src/utils/money.ts`, `checkout.ts`, `productForm.ts`, `setupForm.ts` | 3.1, 3.2, 3.8, 3.9 |
| `src/api/client.ts`, new `api/recorded.ts` | 3.3, 3.4 |
| new `src/settings/shopSettings.ts`; `hooks.ts`, `i18n/LanguageContext.tsx` | 3.5 |
| new `src/auth/bootScreen.ts`; `AuthContext.tsx`, `App.tsx`, `Layout.tsx` | 3.6 |
| `src/utils/cartStore.ts`; remove money parts of `saleMath.ts` | 3.7, 3.1 |
| `src/pages/*.tsx`, new `SetupPage.tsx`, `RecoveryPage.tsx`, `components/BackupPanel.tsx` | 4 |
| `src/i18n/types.ts`, `ar.ts`, `en.ts` | 4.6 |
| new `RUNBOOK.md` | 6 |

Do not change: `migrations/0001_initial.sql` (add a new `0002_…` file instead if the schema ever changes), the old shop data in `%LOCALAPPDATA%\Safqa-development\`, `utils/print.ts`, or the `index.css` print rules.

## 9. Risks

- **Lost replies:** never retry under a new reference after an unknown outcome. Look it up first (2.2 tests 6–8, 3.4 tests 4–7).
- **Old payment gaps** stay as they are (section 5).
- **Cash refunds need an open shift** (2.7 test 5).
- **Restore replaces everything** after the backup date, and the screen must say so.
- **Daily backups are on the same disk.** Copy them to USB (runbook).
- **No way back to Django** after real desktop sales.

## 10. Progress log

- [x] 1.1 source snapshot
- [x] 1.2 legacy evidence fixed
- [x] 1.3 Rust test tooling
- [x] 1.4 frontend test tooling + first test
- [x] 2.0 Shop helper + `data_root`
- [x] 2.1 first open + login (incl. NEW `close_aborted_fresh`)
- [x] 2.5 products (incl. NEW `refresh_product`) · 2.6 settings
- [x] 2.2 selling · 2.4 drawer · 2.3 debts
- [x] 2.7 history · 2.8 reports · 2.9 staff
- [x] 2.10 backup
- [x] 2.11 exe name + icon
- [x] 3.1 money · 3.2 checkout
- [x] 3.3 api client · 3.4 recorder
- [x] 3.5 shop settings functions · 3.7 cart test · 3.8 product form · 3.9 setup form
- [x] 3.6 boot/auth
- [x] 4.1 SalesPage
- [x] 4.3 Setup/Recovery
- [x] 4.2 ProductsPage
- [x] 4.4 thin pages (History, Debts, Register, Payments, Reports, Users; Settings and Login are not in this tick)
- [x] 4.5 no Django · 4.6 translations
- [ ] 5 click-through
- [ ] 6 installer + switch-over

Log:

- 2026-11-21: New plan written. Old plan and notes moved to `old-plan/`.
- 2026-11-22: Plan rebuilt around function contracts and test-first. Step 1.2 done: `legacy-anomalies.json` copied into the evidence folder, snapshot hard link replaced with a real copy (sha `4ff92a89…` unchanged), byte copy `legacy-original.sqlite3` made (sha `fa24761e…`, same as `backend/db.sqlite3`). The source zip was interrupted and needs redoing.
- 2026-11-22: The owner removed `backend/`, `docs/`, `old-plan/`, `AGENTS.md`, `run.ps1`, `req.txt` and `user-stories.html`. The Rust crate still compiles (`cargo check --locked` passed), and no app code referenced them. The old shop data survives only in `%LOCALAPPDATA%\Safqa-development\20261116T115315Z\`.
- 2026-11-22: Step 1.1 done with git (first commit `b2118f3`). Clean-up: removed `tools/`, `.venv/`, the template `frontend/README.md`, the interrupted source zip, and the old-plan `capture-*` / `import-*` run folders in `%LOCALAPPDATA%\Safqa-development\`. Only `20261116T115315Z\` is left there (hashes `fa24761e…` / `4ff92a89…` unchanged). `cargo check --locked` and `npm run build` both pass.
- 2026-11-22: Step 1.4 done. Vitest 5.1.1 added; `npm test` runs one test (`desktopInvoke('app_status')` through `src/test/fakeInvoke.ts`), `src/test/memoryStorage.ts` written. `npm run build` passes.
- 2026-11-22: Steps 1.3, 2.0 and 2.1 done. `tempfile` and the optimised test profile added; `tests/common/mod.rs` (`Shop`, all 45 non-dialog commands) and `tests/first_open.rs` (4 tests) written; `cargo test --test first_open` passes with default features. New `maintenance::close_aborted_fresh` (called from `Store::startup`) moves a cut-off setup's files into `aborted-setups/<id>/` and returns the shop to `first_run`. New `data_root` in `lib.rs` (debug builds only honour `SAFQA_DATA_DIR`). Plan 2.1 test 4: `auth_me` takes no session id, so the old session is checked with `settings_get`.
- 2026-11-22: Steps 2.5 and 2.6 done. `tests/products.rs` (4 tests) and `tests/settings.rs` (1 test) pass, and `cargo test` is green (first_open 4, products 4, settings 1). Tests 2.5-1, 2.5-2 and 2.6-1 were already green; 2.5-3 and 2.5-4 were red until the new `refresh_product` in `catalog.rs` (called by `variant_delete`: product price = first active size, no active size = product off, one activity-log row only when the product changed). New test helper `shop.call_err` returns the error code plus its details. `eslint.config.js` now ignores `src-tauri`, so `npm run lint` runs (0 errors, 2 warnings).
- 2026-11-22: Steps 2.2, 2.4 and 2.3 done. `tests/selling.rs` (10), `drawer.rs` (2) and `debts.rs` (7) written; `cargo test` is green (first_open 4, products 4, settings 1, selling 10, drawer 2, debts 7) and `cargo check --locked` passes. No test was red, so no app code changed. Checked that 2.3-5 really guards the report: with the `d.sale_id IS NULL` rule removed it fails (80.00 instead of 60.00), then the rule was put back. New test helpers: `shop.debt`, `shop.receive`, `shop.today_report`, plus `sale_input` / `payment_input` for tests that must send the same reference twice.
- 2026-11-22: Steps 2.7, 2.8 and 2.9 done. `tests/history.rs` (6), `reports.rs` (5) and `staff.rs` (2) written; all were green on the first run, so no app code changed. `cargo test` is green (first_open 4, products 4, settings 1, selling 10, drawer 2, debts 7, history 6, reports 5, staff 2) and `cargo check --locked` passes. Checked that the tests really guard the rules (each break fails the test, then the file was put back): refund counting only one payment and debts left uncancelled both fail 2.7-2; the `d.sale_id IS NULL` rule removed from `payments_history` fails 2.8-5 (a third, mirrored row); cancelled sales counted in the totals fail 2.8-2 (180.00 instead of 150.00).
- 2026-11-22: Steps 2.10 and 2.11 done. `tests/backup.rs` (2 tests) written; both were green on the first run, so no app code changed. The dialog-based commands now have test helpers in `tests/common/mod.rs`: `shop.backup_to`, `shop.restore_prepare_from` and `shop.import_prepare_from` (the last one is for the hand check of the old shop data, no test uses it). Checked that 2.10-1 really guards the rule: the old session is cleared in two places (`apply_restore` and `Store::install_fresh`), and with both cleared the test fails on `unauthenticated` (the old session still worked), then both files were put back byte for byte. `tauri.conf.json` now has `mainBinaryName: "Safqa"` and `bundle.icon: ["icons/icon.ico"]`; `npm run desktop:check` passes. Importing the old shop data is still a hand check.
- 2026-11-22: Steps 3.1, 3.2, 3.5 (functions), 3.7 (test), 3.8 and 3.9 done, test-first. New `utils/money.ts`, `utils/checkout.ts`, `utils/productForm.ts`, `utils/setupForm.ts` and `settings/shopSettings.ts`, with tests for money (6), checkout (6), `cartPersistence` (2, the existing code already behaved correctly) and `mergeProtected` (1). Nothing is wired into a screen yet; `saleMath.ts` and `cartStore.ts` are untouched. `cartPersistence`'s strict line schema has no `unavailable` field, so the screen step must allow it there or strip it before saving.
- 2026-11-22: Steps 3.3, 3.4 and 3.6 done, test-first (`client.test.ts` 1, `recorded.test.ts` 7; `npm test` green). `api/client.ts` is rewritten on `desktopInvoke` (session in memory, `authed`, `apiErrorCode`, `errorMessage`, `onSignedOut`, `parseAuditDetails`, one `api.*` method per command; the 5 recorded commands are left out on purpose). New `api/recorded.ts`, `auth/bootScreen.ts`, placeholder `SetupPage` and `RecoveryPage`; `AuthContext`, `App`, `Layout`, `LoginPage` and the i18n `errors` / `recovery` groups are rewired; `hooks.ts` and `LanguageContext` got the smallest edit to compile. **Broken until step 4 (old api shapes): SalesPage, ProductsPage, HistoryPage, DebtsPage, RegisterPage, PaymentsPage, ReportsPage, SettingsPage, UsersPage.** Everything else type-checks.
- 2026-11-22: Steps 4.2 and 4.4 (thin pages) done: Products, History, Debts, Register, Payments, Reports and Users are on `api.*`, the recorder and the money functions. New `api/runWithRecovery.ts` (a lost reply → `recorder.resolve()` → saved / recovered / pending), used by Debts and Register. `formatMoney` now takes Rust money text only (via `wireToCents`); new `formatCents` for cents. Payments and Reports now send `preset` to Rust (no browser-date maths). The report shows `collections` and `manual_debts`. History and Reports read the shop name and receipt text from `ShopSettingsProvider`. `npm test` green (24); no type or lint errors in these pages.
- 2026-11-22: Step 4.1 done, with the Settings page and `BackupPanel` (4.4 rows). `ShopSettingsProvider` (shop name, currency and language now come from it, language by `pickLanguage`), `CartProvider` (one cart per cashier, kept over log out and restart; the sale being paid keeps its reference in the checkout draft), `PendingBanner` (checks once after login and after any unknown outcome) and the new SalesPage are in. Old `cartStore.ts` and `saleMath.ts` are deleted. `cartPersistence` now accepts `unavailable`. `recorded.ts` got `onUnsettled` so the banner sees unknown outcomes from every page. `npm test` green (24), `tsc -b` and `vite build` clean, lint 0 errors. Not clicked through yet (step 5).
- 2026-11-22: Steps 4.3, 4.5 and 4.6 done. `SetupPage` (new shop, or import: counts, grouped warnings, the old owner's login) and `RecoveryPage` (try again, restore from a backup) are built on three small shared parts: `BootCard`, `CandidateSummary` and `CandidateConfirm`. `BackupPanel` uses `CandidateSummary` too, so its empty counts row is gone. The `/api` proxy is removed from `vite.config.ts`; the 4.5 grep finds only the `safqa_token` clean-up line. New `setup.*` and `candidate.*` texts and the extended `recovery.*` texts are in `ar.ts` and `en.ts`. Debt payments with no drawer now have their own message (`messages.debtCashMissed`). `cartPersistence.load` removes a cart record that fails its schema, so the next save works. `npm test` (24), `tsc -b`, lint (0 errors), `npm run build` and `desktop:check` pass. Not clicked through yet (step 5).
- 2026-11-22: `SetupPage` now has the third first-open choice, "Restore a backup" (`restorePrepare` → `CandidateSummary` / `CandidateConfirm` with a warning → owner login from the backup → `restoreApply`), sharing one pending-file state with the import choice. Rust already allows restore in `first_run` (`candidate::scope` → `Scope::FirstRun` → `prepare_fresh` / `publish_fresh`), so no Rust change. New `setup.restoreBackup` / `restoreHint` / `restoreWarning` texts in `ar.ts` and `en.ts`.
- 2026-11-29: Test review follow-up (details in docs/test-coverage.md). Fixed: old-shop import had been refused for every database since migration 0002 (`import.rs` now leaves `sales.cash_received_cents` empty). Still open: no screen shows the daily-backup warning; the successful old-shop import tests (`tests/legacy_import.rs`) are ignored until the old schema is added as a fixture, so step 5 must try a real import with a copy.
