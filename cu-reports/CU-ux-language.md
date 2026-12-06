# CU-ux-language

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS. The till can complete a keyboard cash sale, but it gives no shortage warning, loses sight of Pay at common window sizes, and mislabels credit as cash in Reports.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| U1 | Arabic | RTL, translated controls, legible mixed-script content | Both roles' available pages mirrored right to left. Mixed catalogue and money remained legible. Role keys, audit entries, report period keys, generated register text and picker labels stayed English. | FAIL |
| U2 | English | LTR and translated UI | Both roles' available pages and applicable dialogs switched to English and LTR. The shared shop's Arabic data remained visible, and a receipt in the originally English shop used the prefilled Arabic footer. Returned the display to Arabic. | FAIL |
| U3 | Window sizes | Total and Pay stay visible; controls fit | Maximized and approximately 1366 × 768 kept the tested cart controls in view. At approximately 1024 × 768 both total and Pay required scrolling. Snapped half-screen hid Pay with four lines. Details below. | FAIL |
| U4 | Keyboard only | Logical Tab order, visible focus, Enter and Esc | Reached confirmation without the mouse on the shared shop. Completed a separate keyboard-only sale on the side shop. Enter activates focused buttons and Escape dismisses checkout. Tab traverses many controls, and rail focus is subtle. | PASS |
| U5 | Feedback | Plain, localized and readable, including missing or invalid entries | Empty sign-in gave the same credentials error as a bad login. English product errors were clear and inline, but recentered the dialog. Checkout gave no shortage feedback. Audit text includes internal fields. | FAIL |
| U6 | Dangerous actions and empty states | Explain consequences and allow backing out | Sale cancel, product delete, drawer close and restore had dialogs and were dismissed. Full-cart sign-out had no confirmation, though the cart survived. Empty states checked in side-english before adding data. | FAIL |
| U7 | Consistency | Consistent money, dates, and action labels | Totals use localized grouping and two decimals. Inputs and audit details use raw Western numbers. Dates across table, header and receipt differ in order and clock style. Sales and repayments share the Sale badge, and Reports' Cash series includes debt. | FAIL |
| U8 | Speed | No disruptive lag, flash or jumps | Pages and dialogs responded promptly on the small fixture. There was visible resize reflow and field movement on product validation. No sustained flicker or stall was observed. | PASS |
| U9 | Till targets | Comfortable mouse and touch targets | Main buttons were comfortable with a mouse. Small cart-line controls, category arrows and tightly spaced row actions required more precision. Physical touch was unavailable. | PARTIAL |
| U10 | First cashier story | Recount a new worker's route and sticking points | Story in section 3, based on the screens and checkout exercised. | PASS |

**Count: 3 PASS, 6 FAIL, 1 PARTIAL.**

### Screen and language coverage

Owner visited sign-in, Selling, Products, Sales History, Register, Debts, Payments, Reports, Users and Settings in both languages. Opened checkout, sale cancellation, drawer close, debt payment, product edit/delete, staff password reset, backup picker and restore confirmation. Staff management exposes reset and status actions; no general user editor was visible. Cashier visited sign-in and the same pages except Users in both languages. Cashier opened checkout, drawer close and debt payment in both languages. Products was read-only, sale cancel was absent, and Settings offered no enabled Save or backup/restore. Those owner-only dialogs were unavailable as cashier.

| Surface | Arabic display | English display |
| --- | --- | --- |
| Sign-in and shell | Sign-in Arabic. Header role remains admin or user. Desktop title Safqa and the language switch English are visible. Expanded compact rail shows POS. | Sign-in and controls LTR. Shared-shop avatar retains م. The language switch intentionally reads العربية. The accessibility window/document label retains Safqa POS \| صفقة. |
| Selling and variants | Product data remains Soap, Water, Bar, Bottle, Pack of 6, Drinks and Cleaning where entered that way. Size controls and checkout labels are Arabic. | Existing Arabic catalogue content renders as entered: أرز، زيت زيتون، سكر، شاي، مواد غذائية، مشروبات، ١ كغ/1 كغ، 5 كغ، 1 لتر، صغير and كبير. The long rice range wraps the second SYP onto a new line. |
| Products and editor | English names, categories and variant data remain as entered. Editor and delete prompt Arabic. The variant switch has no visible text. | Same saved Arabic product and category strings as Selling. Editing Soap showed English controls. |
| History and cancellation | Screen and confirmation Arabic; cashier IDs and stored names remain as entered. #19 displayed Cash beside Debt. | Screen, controls and cancel prompt English. The receipt from the English side fixture still ends شكراً لكم. |
| Register and Close | Visible generated movement Cancel sale #20; close-out report includes (Z). Close form labels are Arabic. | English controls and close dialog. User-entered descriptions retain their stored value. |
| Debts and Record payment | Labels Arabic. Ahmad, ahmad and Sara are stored names. Empty payment copy mentions a selected filter inside a dialog with no visible filter. | Arabic customer names أحمد، احمد، محمد and اختبار الصندوق remain as entered. UI controls English. |
| Payments | Labels Arabic, including بيع for checkout and debt collections. | Labels English, including Sale for both kinds of movement. |
| Reports | Raw today visible below the summary. The earlier history report also recorded this_week, this_month and custom. Soap (Bar) and Water (Bottle) reflect catalogue names. | Labels English with raw lowercase today still shown in the summary. English product data shown in this fixture. |
| Users and password reset | Visible audit labels/values included cancel, create, sale, debt, sale_id, voided, true, order_number, total, amount and customer_name. The earlier auth report additionally recorded update, user, is_active, false and password_changed. Reset password dialog itself was Arabic. | Page and reset dialog English. The audit rows retain customer names احمد، محمد، أحمد and اختبار الصندوق. |
| Settings and backup/restore | SYP as the stored currency, USB in backup copy. Native picker strings included Save As, Save, Open, Cancel, File name, Files of type, Save as type, All Files and Safqa backup (*.sqlite3). The in-app restore confirmation is Arabic. | Shop name and receipt header متجر صفقة and footer شكراً لكم are saved text. The App language value العربية still shows the shop preference while the header switch displays English. Backup picker and restore confirmation English. |

The keyboard path was exercised from a fresh Selling screen in the side fixture. After reload, Tab ten times reached CU Soap's plus. Enter added one. Six forward Tab positions from the product plus reached Save sale, though I found it by passing into the icon rail and stepping back twice via Clear cart. Enter opened Checkout. Two Tabs reached Cash received. Typing 5000 showed 1000.00 SYP change for the 4000.00 item. Enter while the cash field was focused left checkout open. Three Tabs moved through Sale note and Cancel to Confirm sale, where Enter saved #1. History showed one 4000.00 SYP order and the zero-float drawer expected 4000.00. The on-screen receipt showed the item, order and 4000.00 paid, with no change line. Print appeared below the fold and the toast covered the lower receipt briefly. No keyboard dead end. Escape had already been verified in the shared shop before the side fixture checkout.

### Window sizes

| Actual window | Screens and controls observed |
| --- | --- |
| 2048 × 1104 maximized | Selling displayed total, Save sale and Clear with one and four lines. Four-line total checked as 4,000 + 85,000 + 9,500 + 2,500 = 101,000.00 SYP. No cut-off sale action observed. |
| 1360 × 764 | Selling total and Save sale visible with one line. Products fit, History summary and top row actions fit, Register expected and Close fit, and Debts summary and top row actions fit. Reports print and summary fit, while the lower panels require normal scrolling. Settings Save and backup/restore are below the fold and reachable by scrolling. |
| 1024 × 764 | Selling switches to a product grid above the cart. Even with one line, total and Save sale are below the fold. Vertical scroll is available. History row actions and total, Debts header and first row actions, and Reports summary and Print fit. Menu moves behind a hamburger. |
| 1024 × 1104 snapped half-screen | Selling one line fits, three put Save sale just above the bottom, and adding a fourth hides Save sale. The total is still visible with four lines. Reports print, summary and lower panels fit. |

## 2. Bugs

### Report assigns unpaid sales to cash
- Severity: Critical.
- Screen: Reports → Payment breakdown.
- Steps to repeat: Open Today on the shared shop and compare the cash slice to the sale and payment tally.
- Expected / Actual: Show 29,250.25 SYP checkout cash, 20,000.00 card and 18,249.75 debt. The display showed 47,500.00 cash and 20,000.00 card. Those add to the 67,500.00 sales total only because the unpaid amount is counted as cash. The underlying entries were left intact.

### Insufficient tender looks ready to confirm
- Severity: Critical.
- Screen: Selling → Checkout.
- Steps to repeat: Add a 4000.00 SYP Soap, open cash checkout and enter 3999.99 received.
- Expected / Actual: Show the 0.01 shortage and prevent a fully paid submission until corrected. Amount paid stayed 4000.00, change stayed zero and Confirm sale remained enabled. I canceled. Earlier selling and drawer testers independently committed the short tender and recorded a 0.01 discrepancy.

### Selling scrolls its total and action out of sight
- Severity: Major.
- Screen: Selling.
- Steps to repeat: At 1024 × 764 add one item. Snap to half-screen and try four products.
- Expected / Actual: The worker can see the total and checkout action while ringing up items. Both disappear below the fold at 1024 × 764. On snapped half-screen the four-line cart hides Save sale. Scroll recovers the controls.

### Drawer Close preloads what the cashier is supposed to count
- Severity: Major.
- Screen: Register → Close register.
- Steps to repeat: Open Close on shared drawer #3 as owner or cashier.
- Expected / Actual: Prompt for an independent physical count. Counted total opens filled with 30000.00, the expected cash, and difference zero. A busy worker could accept an unverified count. Dismissed the form.

### Arabic exposes backend words and English receipt defaults to Arabic
- Severity: Minor.
- Screen: Header, Register, Reports, Users, backup picker and printed-content preview.
- Steps to repeat: Sign in with Arabic, view the named screens, and open a backup picker. In the English fixture, save a sale and inspect the on-screen receipt.
- Expected / Actual: Localized, readable labels and defaults. Arabic surfaces show raw codes and English text listed above. The English fixture's receipt ends شكراً لكم.

### Sign-out skips the full-cart prompt
- Severity: Minor.
- Screen: Selling.
- Steps to repeat: Add Soap as owner and press Sign out.
- Expected / Actual: Let the worker confirm leaving an unfinished sale and explain that it is private to their account. Sign-in opened immediately. The cashier saw an empty cart. The owner saw the saved item at next sign-in and cleared it.

### Sale cancellation hides the consequence for the customer's balance
- Severity: Minor.
- Screen: History → Cancel sale #19.
- Steps to repeat: Open the confirmation for the unpaid 2500.00 SYP sale.
- Expected / Actual: State which customer's debt will be cleared and any cash to return. Prompt only says the sale stays in History. Escape dismissed it.

### Payments count and labels imply revenue
- Severity: Major.
- Screen: Payments → All time.
- Steps to repeat: Compare the first rows with History #20 and the linked collection for #15.
- Expected / Actual: Distinguish collected debt, received checkout money and reversed payments. Both collection and checkout show Sale. The view showed 18 orders and 57,511.00, including the original 4,000.00 payment for cancelled #20. Reports' received figure was 53,511.00. Both use summary labels a worker could interpret as net takings.

## 3. Where a user feels lost or annoyed

The cashier signs in and lands on Selling. The six product cards make the first item easy to spot. Water opens a second picker, with small plus and minus targets next to Bottle and Pack of 6. When the customer asks what they owe, the total is easy to see on the wide layout. On the smaller till I could see the item in the cart and still had to scroll to learn the total and find Save sale. That label sounds like the sale is about to post, but it opens another step. I had to read three figures, Amount paid, Cash received and Change to give back, to see where to type. Enter from Cash received left me on the same field. Tab led to Note, Cancel and then Confirm. When looking for the drawer afterwards, I had to hover over the icons because the rail showed no names.

- Minor, navigation: Cash Register and Payments are near other icon-only controls. Tooltips overlap page content or the search box. The compact menu exposes names but hides them behind a hamburger.
- Minor, catalogue and cart: English and Arabic drinks remain separate stored categories. Small category arrows make the other categories easy to miss. Cart line removal is a small X. Clear cart empties immediately and provides no undo. In the Add product form, validation moves inputs and Save as messages appear or clear.
- Minor, debt lookup: أحمد and احمد appear as separate nearby customers, and both Ahmad and ahmad are present in individual debt rows. An empty payment table suggests a filter the worker cannot change in that dialog. Compared with the earlier report about customer history below the table, the individual View button opened a dialog in this pass.
- Minor, History and Reports: Cash beside Debt still obscures whether cash changed hands. The report period key and audit payloads feel like developer information. The cancellation message omits the balance or refund consequence.
- Minor, Settings and restore: Tall settings cards put Save, Back up now and Restore below the fold. Scroll also removes the header. Restore gives filename/date and the replacement warning but no shop name or counts to identify the copy. The native dialogs were English on the Arabic run.
- Minor, empty states: Products explains how an owner can start. Selling says No matching results on a blank catalogue with a blank search. History and Payments likewise blame the selected filter on a never-used shop. Register explicitly says to open it, Debts says no debts, and Reports correctly says no sales were recorded for the period.
- Minor, sign-in and receipt: Empty sign-in shows a generic error at bottom left in Arabic instead of flagging the blank fields. The side receipt's sale toast appeared over its lower region and Print required scrolling. The receipt omitted the 1000.00 change figure I saw before confirmation.
- Cosmetic, button wording: Cash Register uses Open and Close register, Selling uses Save sale and Confirm sale, and debt collection uses Record payment and Pay all. The last term reads like an immediate full payment even though it belongs to a payment form.

## 4. Good things worth keeping

Both directions mirror navigation and field alignment. Ordinary money values keep grouping and two decimals in both languages. The cart and change arithmetic reconciled in the valid checks. Focus rings on fields and product controls are clear. The broad Save sale button is easy to hit once visible. Restore explicitly distinguishes replacing data from canceling.

## 5. Not tested, and why

No physical touchscreen. Window-size coverage is limited to the screens in the matrix, and speed is a qualitative check on this small test ledger. No new print job, import, recovery, password reset, debt payment, deletion, drawer close, or restore was committed during this pass. I inspected existing records and dialogs. Prior problems requiring an actual write or print, such as invalid tender posting, receipt PDF clipping, or currency re-labeling, remain prior-tester evidence. The keyboard sale used the existing side-english fixture after the empty-state checks. It was a dummy purchase with no money transferred.

## 6. Handoff to the next tester

- Main directory: %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa closed via the window X. No Safqa window remains.
- owner / owner1234 / owner (Admin) / active. cashier / cashier5678 / cashier (User) / active. Both signed in and both carts verified empty in Arabic. Inherited disabled users: temp1 / tempfinal123 / cashier / off, and owner2 / owner2345 / owner / off.
- Six active products in SYP: أرز 1 كغ 12000.00 and 5 كغ 55000.00, سكر 1 كغ 9500.00, شاي صغير 7500.50 and كبير 15000.00, Water Bottle 2500.00 and Pack of 6 13500.00, Soap Bar 4000.00, زيت زيتون 1 لتر 85000.00.
- Reports showed 18 active sales and 67500.00 SYP, average 3750.00. History remains #1–#20 with #16 and #20 cancelled, inherited. No main-shop sale was submitted.
- Six open debts across four customers, totaling 62989.50 SYP. Inherited balances: أحمد 51500.00, Ahmad 5000.00, اختبار الصندوق 3989.50, احمد 2500.00; Sara and محمد zero.
- Drawer #3 OPEN, starting and expected 30000.00 SYP. 4000.00 cash sale and 4000.00 cash out offset; debt collections and cash in for this drawer are zero. Closed drawers inherited: #2 started 30000.00 and closed at expected and counted 30250.25; #1 started 50000.00 and closed at 77500.50 expected and 76500.50 counted.
- Settings: متجر صفقة, Arabic RTL, SYP, auto-print OFF, receipt header متجر صفقة and footer شكراً لكم. Bilingual checks used the header switch, which was returned to Arabic. No Settings form save or backup/restore submitted.
- Main shop end state matches the handoff. Side-english was empty during U6. It now contains the isolated CU Soap / Bar product and dummy sale #1 for 4000.00 SYP in open drawer #1 with a zero float and 4000.00 expected. Its test cart is empty. The side window was also closed.
