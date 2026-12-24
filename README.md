<div align="center">

<img src="frontend/public/favicon.svg" width="96" alt="Safqa logo">

# Safqa

**A simple till for a small shop, in Arabic and English.**

[Download for Windows](https://github.com/abdallahzeine/Safqa/releases/latest) · [Features](#features) · [Run from source](#run-from-source)

</div>

![The sales screen: products on one side, the current sale and its total on the other](.github/images/sell.png)

Ring up a sale, take the money and print a receipt. Safqa keeps track of what the shop sold, who owes it money, and how much cash should be in the drawer.

It runs on one Windows PC. It needs no internet connection, and it works with or without a printer.

## Features

### Selling and receipts

| | |
|---|---|
| ![Paying with cash, card, pay later or part now](.github/images/payment.png) | ![One receipt in English and one in Arabic](.github/images/receipts.png) |

- Take cash, card, pay later, or part now and the rest later. Safqa works out the change.
- Give a product several sizes, each with its own price. Switch a product off without deleting it.
- Look up old sales, return items, or cancel a sale.
- Print receipts, customer statements, drawer close-outs and reports, or just view them on screen.

### Cash and customer debts

| | |
|---|---|
| ![The cash drawer and what should be in it](.github/images/cash-drawer.png) | ![A customer's account with purchases, payments and balance](.github/images/customer-debts.png) |

- Open the drawer in the morning, record cash put in or taken out, then count and close in the evening.
- The owner sees how much cash should be there. The cashier counts without seeing it.
- Keep one account per customer, with debts, payments, a credit limit and a printable statement.

### Reports

![Net sales, orders, payment types and returns for the day](.github/images/reports.png)

- See totals for a day, week, month or chosen dates, for one cashier or one shift.
- Search the activity log to see who did what and what changed.

### Made for the shop

| | |
|---|---|
| ![The same screen in English and in Arabic](.github/images/languages.png) | ![The sales screen in the light and dark themes](.github/images/light-dark.png) |

- Use it in Arabic or English, in light or dark to match Windows.
- Give the owner and each cashier their own sign-in. The till can lock itself when idle.
- Get automatic daily backups, with a second copy on a USB drive if you choose one. Copies go back a year.
- Start a new shop, bring in data from the old system, or restore a backup.

## What you can count on

- Every sale is kept.
- A sale is never saved twice, even if Pay is pressed twice or the app closes mid-payment.
- Money is exact to the cent.

## What it doesn't do

Safqa doesn't count stock, scan barcodes, apply discounts or tax, run an online shop, or connect several tills.

## Install

1. Download the `setup.exe` file from the [latest release](https://github.com/abdallahzeine/Safqa/releases/latest). It is about 290 MB because it includes everything needed to install offline.
2. Run it on Windows 10 or 11 (64-bit). The installer isn't signed yet, so Windows may show "Windows protected your PC". Choose **More info**, then **Run anyway**.
3. Open Safqa and start a new shop.

Printing hasn't been tested on a real thermal printer yet, so print a test page before relying on it.

## Run from source

You need:

- Windows 10 or 11 with Microsoft Edge WebView2 (Windows 11 already has it)
- [Node.js](https://nodejs.org) 22 or newer
- [Rust](https://rustup.rs) 1.90 or newer, with the `stable-x86_64-pc-windows-msvc` toolchain
- Visual Studio Build Tools with the "Desktop development with C++" workload

Start the app:

```powershell
cd frontend
npm install
npm run desktop:dev
```

Build the installer:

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

## Built with

- **Desktop shell:** [Tauri 2](https://tauri.app)
- **App core:** Rust, with a SQLite database
- **Screens:** React 19 and TypeScript, styled with Tailwind CSS 4 and daisyUI 5

## Project layout

| Folder or file | What's in it |
|---|---|
| `frontend/src` | The screens: pages, components, translations and the calls to the app core |
| `frontend/src-tauri/src` | The app core: selling, drawer, debts, reports, documents, backups and staff |
| `frontend/src-tauri/migrations` | Database changes, applied in order |
| `frontend/src-tauri/tests` | App core tests, one file per feature area |
| `frontend/src-tauri/src/bin/maintenance.rs` | A developer tool for setting up, inspecting and exporting a shop database (`npm run desktop:maintenance`) |
