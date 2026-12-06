# CU-auth

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS — setup, login and staff management work, with confusing feedback and localization gaps. 14 PASS, 2 FAIL, 1 PARTIAL, plus 1 SKIPPED subcheck.

## 1. Results
| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| A1 | First launch | Three clear setup choices, Arabic RTL | New shop, legacy import, and restore were all visible with descriptions. Layout was RTL. | PASS |
| A2 | New shop form | Reject invalid input and create fixed shop | Empty fields showed inline required and minimum-eight-character errors. A short matching password was rejected. A missing shop name alone was rejected. متجر صفقة was created in Arabic with SYP, then the login screen opened. | PASS |
| A3 | Login | Invalid attempts refused, owner lands on selling | Empty, wrong password, and unknown user all showed the same Arabic invalid-credentials toast at the bottom left. The owner reached selling. | PASS |
| A4 | Restart | Return to login | Clicked the Windows X, then reopened with the same data directory. Login appeared without setup. | PASS |
| A5 | Add users | Create three accounts with correct roles and reject duplicate and short credentials | Created cashier and temp1 with the User role and owner2 with the Admin role. Duplicate cashier produced a clear Arabic toast. A five-character password was rejected with an English browser validation message. | PASS |
| A6 | Cashier first login | Require a new password, reject short and mismatched entries | The change screen blocked access, prefilled the current password, rejected both invalid entries in Arabic, and sent cashier to selling after saving cashier5678. | PASS |
| A7 | Cashier menus | Restrict owner actions | Selling, Products, History, Register, Debts, Payments, Reports and Settings opened. Products exposed no add/edit action. Users was absent. Settings showed an admin-only notice, disabled Save and no backup action. History had zero sales, so per-sale cancellation could not be checked. Register offered Open and Debts exposed Add debt. | PARTIAL |
| A8 | Switch users | Logout returns to sign-in and each account gets its own session | Owner logged out, cashier signed in, and cashier signed in again with the replacement password after logout. | PASS |
| A9 | Reset temp1 | Require password change on next login | Owner reset to tempreset123. Temp1 signed in with it, was required to choose a new password, and reached selling after choosing tempfinal123. | PASS |
| A10 | Disable temp1 | Valid credentials no longer work | Users showed temp1 stopped. Login with tempfinal123 stayed at sign-in and showed the invalid-credentials message. | PASS |
| A11 | Owner password | Change and restore owner1234 | Users → Reset password on owner signed the owner out. ownerTemp123 reached the compulsory change screen. Changed back to owner1234 and verified successful sign-in after restart. | PASS |
| A12 | Last owner | Keep at least one active owner and explain refusal | Disabled owner2 and tried to disable owner. Arabic toast said “لا يمكنك إيقاف حسابك بنفسك.” (“You cannot disable your own account.”) Owner remained active. The UI has no demotion control. | PASS |
| A13 | Audit log | Make events understandable to the shop owner | Actor and time were visible, but the Arabic screen logged English keys and IDs such as update, user #4, is_active: false and password_changed: true. | FAIL |
| A14 | Reload and restart | Predictable session behavior | F5 and Ctrl+R each returned from Users to Selling while preserving owner sign-in. The Windows X followed by reopening required login. Reload works but loses the current page. | PASS |
| A15 | Double launch | Only one window | Two consecutive PowerShell launches produced one visible Safqa window. | PASS |
| A16 | English setup | English and LTR throughout | Created English Test Shop, signed in and visited all eight other owner pages. English UI mirrored to LTR and displayed SYP. Settings nevertheless seeded the Arabic receipt footer شكراً لكم. | FAIL |
| A17 | Legacy import preview | Cancel quietly, reject wrong files and credentials, summarize the copy | Native picker Cancel returned quietly. A small existing text file was rejected with “This old shop database can't be imported.” The authorized copy produced the counts and warnings below. Incorrect credentials showed the Arabic invalid-credentials toast and left the form available for retry. Cancel returned to the three choices. | PASS |
| A17 (final import) | Commit the legacy import | Authenticate with the original owner | Original owner credentials were unavailable. The import was cancelled. | SKIPPED |

## 2. Bugs

### Arabic audit log exposes technical English
- Severity: Minor.
- Screen: Users → Audit log.
- Steps to repeat: In Arabic, add a user, reset a password, and disable an account. Read the latest rows.
- Expected / Actual: Show plain-language Arabic actions and the affected account name. Rows showed raw values such as “update”, “user #4”, “is_active: false”, and “password_changed: true”; the target name was absent in several updates.

### English shop starts with an Arabic receipt footer
- Severity: Minor.
- Screen: English setup → Settings → Receipt.
- Steps to repeat: Create a fresh shop with English selected, sign in and open Settings.
- Expected / Actual: The default receipt footer follows the selected language. The English shop had “شكراً لكم” prefilled. The surrounding UI was English and LTR.

### Short staff password produces English validation in Arabic
- Severity: Minor.
- Screen: Users → Add user.
- Steps to repeat: Enter a new username and a five-character password, then press Add user.
- Expected / Actual: Give the minimum length in Arabic. The browser displayed “Please lengthen this text to 8 characters or more (you are currently using 5 characters).”

### Empty login gives an invalid-credentials toast
- Severity: Minor.
- Screen: Sign in.
- Steps to repeat: Submit the empty form.
- Expected / Actual: Point to the fields that need filling. A transient bottom-left toast said the username or password was incorrect. The same message was clear enough for actual wrong credentials.

### Cashier Products empty state offers an unavailable action
- Severity: Minor.
- Screen: Products as cashier, with an empty catalogue.
- Steps to repeat: Sign in as cashier and open Products before adding any products.
- Expected / Actual: Explain the empty catalogue in terms the cashier can act on. The message says to add the first product, while the cashier has no Add button.

## 3. Where a user feels lost or annoyed

- Selling and navigation: On first login the collapsed sidebar is icon-only. Hover reveals names. The product area says no matching results even with no query, so a first-time owner has to work out whether to change the search or create stock.
- Users: The roles appear as “مستخدم” and “مدير” (User and Admin), while the session header uses English role codes “user” and “admin” in Arabic. A shop owner has to infer which role means cashier.
- Sign-in and password change: Feedback appears away from the fields at bottom left and successive errors can stack. On forced password change, the reason arrives in a toast and the screen has no visible back or sign-out action.
- Settings as cashier: The page looks like a settings form before showing the admin-only note and disabled Save. The cashier finds out after opening a page they cannot save.
- Disabled-account login: The generic error protects account status but gives the worker no indication to ask the owner after their known password stops working.
- Owner password change: Settings has no password change action. Self-reset is available under Users, signs the owner out, and makes them sign in with the temporary password before choosing a final one.
- Users: The active-state label “نشط” is also used as the action to reactivate a stopped account. Disabling another account takes effect in one click. On the sole owner, Disable still looks available until the self-disable refusal appears.
- Reload: F5 and Ctrl+R drop the owner back into Selling. If the owner was reading audit rows, they have to open Users again.
- Import picker: Windows labels the dialog in English on this PC. The invalid-file toast gives no hint to choose a database file. The preview separates warnings from counts, but labels such as “sales lines”, “user roles”, and the count of retained unknown settings are more technical than the headline totals. At the tested window size, the owner credentials and Cancel sit below the summary and require scrolling.
- Setup language: A new empty data folder launched after the English test showed English until switched back. The main shop had already reopened in Arabic and retained its own Arabic setting.

## 4. Good things worth keeping

- The three setup cards distinguish starting fresh, legacy import and backup restore. Setup validation clearly highlights the fields that need fixing.
- Owner and cashier both land directly on Selling. The temporary cashier password cannot reach Selling until changed, and the replacement password works on a fresh sign-in.
- A disabled cashier could no longer sign in. The last active owner stayed active when self-disable was attempted. Double launch resulted in one window.
- The import preview identifies the file and shows 12 products, 10 sizes, 10 sales, 13 sale lines, 10 sale payments, 6 debts, 1 debt payment, 4 drawer sessions, 6 cash movements, 4 users, 4 user roles, 11 settings and 203 activity entries. It clearly says existing data problems carry forward and explains what to do for staff with missing passwords.

## 5. Not tested, and why

- A7 sale cancellation and existing-product edit controls were unavailable on the empty shared shop. No product or sale was created to preserve the auth end state. The cashier did see an Add debt button and Reports, which opened. No debt was saved.
- A12 demotion has no UI control. The attempted action was Disable, and the message specifically described self-disable.
- A17 final legacy import was skipped because the original owner credentials were unavailable. The invalid-file check used the existing 1 KB plain-text .gitignore, avoiding an additional file write.

## 6. Handoff to the next tester

- Shared data folder: %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa is closed.
- owner / owner1234 / owner (Admin) / active. Password restored and verified after a restart.
- cashier / cashier5678 / cashier (User) / active. First-login password change completed and replacement verified by signing in again.
- temp1 / tempfinal123 / cashier (User) / off. Login refused with this password.
- owner2 / owner2345 / owner (Admin) / off.
- Shop contents: zero products, zero sales, zero debts. Drawer closed, never opened, no starting cash and no drawer sessions. All carts are empty.
- Settings: متجر صفقة, Arabic (RTL), SYP. No Settings edits. Receipt header متجر صفقة and footer شكراً لكم are the defaults seen in Settings.
- End state matches the auth plan. The English and import checks used their own folders. The legacy import was cancelled.

