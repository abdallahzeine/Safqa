# Safqa: how complete is this till?

Date: 29/11/2026. Read-only review. No code was changed.
Sources: `docs/level-understanding.md` (the spec), `FIX-PLAN.md`,
`cu-reports/CU-FULL-REPORT.md`, `cu-reports/tour/INDEX.md` plus the 52 PNG
screenshots (viewed: 14, 28, 29, 35, 46, 51 and the index notes for the rest),
`frontend/src/pages`, `frontend/src-tauri/src` (commands, sales, register,
debts, reports, documents, printing, settings), `frontend/src-tauri/migrations/`,
and the Rust + React tests. I did not touch the real shop data folders.

## 1. Verdict

- Ready for a real small shop: **about 70%**. The till takes money correctly and
  keeps records safe, but daily needs like discounts, single-item returns and
  stock warnings are missing, and the real receipt printer is still untested.
- Against the spec (`level-understanding.md`): **about 90%**. Almost everything
  the spec asks for exists and is tested. Still open: the real-printer check
  (FIX-PLAN 5.5) and the second hands-on test run (step 6).
- Biggest blocker: **printing on the shop's real receipt printer has not been
  tried yet** (only "Microsoft Print to PDF" on a test PC). If the paper comes
  out wrong at the counter, nothing else matters.

## 2. Spec coverage

| Area | Status | Evidence | Gap |
|---|---|---|---|
| Setup and first open | Done | `SetupPage.tsx`, shots 01–03, `import.rs` + `candidate.rs` | Real old-shop login never tried with the true owner password (not verified) |
| Login and users | Done | `LoginPage.tsx`, `UsersPage.tsx`, shots 04–05, 32–33, 43; forced password change in code | Cashier menu screens were skipped in this tour (needs a person to change the cashier password, INDEX.md) |
| Products | Done | `ProductsPage.tsx`, shots 07–10; `catalog.rs` unique names, 80-char limit | None against spec |
| Selling and payment choices | Done | `SalesPage.tsx`, shots 11–16; cash/card/pay-later/part-now, short cash refused (`checkout.rs`, `cash_tender.rs`) | Card saves with one tap (on purpose, FIX-PLAN D2); a slip of the finger needs a History cancel |
| Drawer / register | Done | `RegisterPage.tsx`, shots 17–21; counted-from-empty close, expected/counted/difference (`register.rs`) | None against spec |
| Debts | Done | `DebtsPage.tsx`, shots 22–25; customer ledger, owner-only manual debt, statement document (`documents.rs`) | Customer is only a typed name; similar names are only suggested, never joined (on purpose, D6) |
| History and cancelling | Done | `HistoryPage.tsx`, shots 26–28; search by order/customer/cashier, owner-only whole-sale cancel (`cancellation.rs`) | Only whole sales can be cancelled; a single wrong item cannot be returned (see Must-have 2) |
| Reports | Done | `ReportsPage.tsx`, shots 29–31; cash/card/pay-later split plus collected-from-debts (`reports.rs`, `report_split.rs`) | None against spec |
| Printing | Partial | Native Rust documents + Windows printing done in code (`documents.rs`, `render.rs`, `printer.rs`, `print_commands.rs`); shot 35 shows printer settings; PDF check passed 29-11 (FIX-PLAN log) | Not yet tried on the shop's real receipt printer (step 5.5 open); cash-drawer kick not verified |
| Settings | Done | `SettingsPage.tsx`, shots 34–36; shop name, language, currency (with warning), receipt lines, auto-print, printer, paper width | None against spec |
| Backup / restore / recovery | Done | Shot 35 + 51; manual backup, restore preview with shop name/date/counts, daily auto copies, recovery with true reason | Daily copy restores on day one only if a sale happened that day (by design) |
| Language | Done | Full Arabic RTL + English, `ar.ts`/`en.ts` + `noRawKeys.test.ts`; shots 36–41 English tour | Product and customer names stay as typed (expected, not a bug) |
| Old-data import | Partial | `import.rs` (legacy snapshot import) + import preview screen, tests exist | Never tested with the real old database and the real owner login (CU report section 5, still open) |

## 3. Missing features

Must-have (the shop will hit these in the first weeks):

- **Discount / price override at the till** — no discount key, no "sell it for X".
  Every shop gives a regular a better price sooner or later; today the cashier
  must edit the product price (owner only) or mis-record the sale.
- **Return of a single item** — only whole-sale cancel exists (`cancellation.rs`
  is whole-sale by design). One wrong item in a 10-item sale forces cancelling
  everything and re-ringing it, with the customer waiting.
- **Stock counts and low-stock warning** — no quantity field anywhere (tables in
  `0001_initial.sql` hold no stock column). The spec says "no stock counting",
  but the shop will run out of things without noticing.
- **Barcode scanner support** — nothing in code or tests mentions a scanner.
  Typing a scanner as keyboard into the search box may work, but it was never
  tried; a shop with a scanner cannot rely on it (not verified).
- **Held / parked cart** — one cart per cashier is kept (`cartPersistence.ts`),
  but a cashier cannot park one customer and serve the next; two people at the
  counter means clearing or mixing carts.

Should-have:

- **Export reports to Excel/PDF file** — reports only print; the accountant gets
  paper, not a file. No export code found (`grep export/csv/xlsx`: nothing).
- **Automatic backup reminders or one-click USB copy** — backup is manual
  (`backup_create`) plus a silent daily copy inside the PC; if the PC dies or
  is stolen with no recent USB copy, everything is gone.
- **Customer phone numbers / simple customer list** — debts key on typed names
  only (`debts.customer_name`); no phone, no list, no reminder of who owes most.
- **Cash-drawer kick on cash sale** — no drawer-kick code found; cashier opens
  the drawer by hand each time.
- **Shift handover between cashiers** — drawer sessions record opener/closer
  names, but there is no handover count-and-sign flow for a mid-day change.
- **App updates story** — no updater code found; owner must get new versions by hand.
- **Weighed items (e.g. 1.5 kg)** — quantities are whole units only
  (`quantity BETWEEN 1 AND 100000`); anything sold by weight cannot be rung up.

Nice-to-have:

- **Profit / cost price per product** — no cost column, so no margin report.
  Fine for a simple till; useful later.
- **Suppliers and purchases** — out of the till's job; a notebook still works.
- **Louder low-paper / printer-offline warning before the queue builds** —
  errors show as a banner after a failed print, which is acceptable.

Out of scope (correctly absent for one offline shop):

- Cloud sync, multi-branch, online shop, online payments, tax/VAT handling
  (spec excludes them; `level-understanding.md` says "What this app is not").

## 4. Quality gaps

- Minor — Compact cart at ~1030 px: second item half-hidden behind the Pay
  footer and needs scrolling (shot 46; INDEX notes it). F13 (total/Pay visible)
  holds, but the dialog list itself still traps items.
- Minor — Last-sale receipt sits in a small scroll area; items below the fold
  are missed at a glance (shot 14; INDEX notes it).
- Minor — Card records the sale with one tap; an accidental tap is a real sale
  until the owner cancels it (shot 14; known risk, FIX-PLAN section 9).
- Minor — Cancel dialog opens on top of the sale-details dialog; two dimmed
  layers and cut-off text behind (shot 28). Readable but feels stacked.
- Minor — Recovery screen shot shows the PC desktop behind the app window
  (shot 51); harmless, but the window was not full-screen during recovery.
- Minor — Cashier-side screens (cashier menu, restricted pages) were not
  captured in this tour because the forced password change needs a person
  (INDEX.md "Missing or odd"). Cashier view is therefore not verified visually.
- Not verified — Real receipt printer and paper cutting on the shop's hardware
  (FIX-PLAN 5.5 open). PDF output was checked; the physical printer was not.
- Not verified — Old-data import with the real database and owner login
  (CU report section 5; still open).
- Closed — All 62 F-IDs from the first test run (F1–F62) are marked fixed in
  `FIX-PLAN.md` sections 5.1–5.6; PDF print check passed 29-11. Only 5.5
  (real printer) and step 6 (second test run) remain open.

## 5. Suggested next steps (in order)

1. Print a receipt, close-out, statement and report on the shop's real printer
   (both paper widths if unsure) and confirm the drawer opens on cash sales.
2. Run the step-6 second hands-on test with a cashier login, a small window,
   and a card-tap mistake that gets cancelled — the exact flows never re-tried.
3. Add single-item return (refund one line, keep the rest of the sale).
4. Add till discount / price override with the reason recorded on the sale.
5. Add stock counts with a low-stock warning, then an Excel export of Reports.

## 6. Tests (rough count, from file lists)

- Rust: 22 integration test files in `frontend/src-tauri/tests/` (selling,
  drawer, debts, reports, backup, printing, documents, recovery and more) plus
  unit tests inside `render.rs`. Every FIX-PLAN step 1–5 has named tests.
- React: 24 test files next to the code (`payInput`, `customerNames`,
  `closeDifference`, `dates`, `auditSentence`, `emptyText`, API client and more).
- No tests (by design or still open): screens themselves (checked by build,
  lint and the hand run), the physical printer, the real old-data import, two
  cashiers at once, touch screen, and anything in section 3 above (no feature,
  no tests).
