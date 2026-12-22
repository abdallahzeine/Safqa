# Safqa

Safqa is a simple point-of-sale (till) app for a small shop. The cashier rings up a sale, takes the money, and prints a receipt. The shop always knows what it sold, who owes it money, and how much cash should be in the drawer.

Safqa runs on a single Windows PC and needs no internet connection or printer. It works in Arabic and English.

## Features

| # | Feature | What it does |
|---|---|---|
| 1 | Selling | Pick products, see the total, and take cash, card, pay later, or part now and the rest later |
| 2 | Products and prices | Add, edit and switch off products, their sizes and prices |
| 3 | Sign-in and staff | Owner and cashier accounts, a till that locks when idle (the owner can turn this off) or with "Lock now", password resets and an owner recovery code |
| 4 | Cash drawer | Open the drawer in the morning, record cash taken out or put in, count and close in the evening |
| 5 | Customer debts | Pay-later accounts, debt payments, credit limits and customer statements |
| 6 | Sales history and returns | Look up old sales, return items, cancel a sale |
| 7 | Receipts and printing | Sale and return receipts, customer statements, drawer close-outs and reports, on screen or printed |
| 8 | Sales reports | Totals for a day, week, month or chosen dates |
| 9 | Shop settings | Shop name, language, currency, receipt text, automatic printing and idle lock time |
| 10 | First-time setup | Start a new shop, bring in data from the old system, or restore a backup |
| 11 | Backups and restore | Automatic daily copies, a second copy on a USB drive, manual backups and restore |
| 12 | Activity log | A plain-words record of who did what and what changed |

Some things Safqa guarantees all the time:

- Every sale is kept.
- A sale is never saved twice, even if Pay is pressed twice or the app closes mid-payment.
- Money is exact to the cent.

Safqa is not meant to do everything. It doesn't count stock, scan barcodes, apply discounts or tax, run an online shop, or connect several tills.

## Built with

- **Desktop shell:** [Tauri 2](https://tauri.app)
- **App core:** Rust, with a SQLite database
- **Screens:** React 19 and TypeScript, styled with Tailwind CSS 4 and daisyUI 5

## Requirements

- Windows 10 or 11, with Microsoft Edge WebView2 (Windows 11 already has it).
- [Node.js](https://nodejs.org) 22 or newer.
- [Rust](https://rustup.rs) 1.90 or newer, with the `stable-x86_64-pc-windows-msvc` toolchain.
- Visual Studio Build Tools with the "Desktop development with C++" workload.

## Run the app

```powershell
cd frontend
npm install
npm run desktop:dev
```

This starts the screens and opens the desktop window. The first time it opens, Safqa asks you to start a new shop, bring in old data, or restore a backup.

To build an installer:

```powershell
cd frontend
npm run desktop:build
```

> If rustup rejects the toolchain named in `frontend/src-tauri/rust-toolchain.toml`, set it for the session first:
> `$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"`

## Run the tests

Screens: type check, lint and unit tests.

```powershell
cd frontend
npx tsc -b
npm run lint
npm test
```

App core: one test file per feature area, in `frontend/src-tauri/tests`.

```powershell
cd frontend/src-tauri
cargo test
```

## Project layout

| Folder or file | What's in it |
|---|---|
| `frontend/src` | The screens: pages, components, translations and the calls to the app core |
| `frontend/src-tauri/src` | The app core: selling, drawer, debts, reports, documents, backups and staff |
| `frontend/src-tauri/migrations` | Database changes, applied in order |
| `frontend/src-tauri/tests` | App core tests, one file per feature area |
| `frontend/src-tauri/src/bin/maintenance.rs` | A developer tool for setting up, inspecting and exporting a shop database (`npm run desktop:maintenance`) |

## Status

All 10 build phases are done:

1. Cash drawer
2. Returns
3. Customer accounts
4. Backups
5. Security
6. Receipts and reports
7. Speed (long lists load 50 at a time; a three-year shop opens in about 7 s on a fast PC)
8. Docs refresh (the code docs match the code, and a checker proves every citation)
9. Fixes from the docs refresh (sale status after returns, undoing imported cash, retry keeps backup warnings)
10. Problems from the shop:
    - A size that was switched off can be switched on again. Pay names every line that can't be sold.
    - Arabic names follow one spelling rule, and History finds a customer by an old name.
    - Sign-in waits longer after 5 wrong passwords. A cashier never sees the expected cash of an open drawer, sees the result of the shift they closed and no other shift, and sees settings read-only.
    - The owner can fix a mistyped drawer count. The activity log can be searched and shows reasons.
    - A failed daily copy no longer stops a sale. Copies reach back a year.
    - "Printed" means the paper came out. The print button never hangs.
    - The preview is the printed picture, and mixed Arabic and English lines read in order.

Not yet checked by hand: the desktop app on a real thermal printer.
