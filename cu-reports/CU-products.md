# CU-products

- Tester / date: Codex / 2026-11-23
- Overall: WORKS WITH PROBLEMS — the catalogue and selling filters work, but duplicate names and very long names can reach the till.

## 1. Results

| ID | Check | Expected | What happened | Result |
| --- | --- | --- | --- | --- |
| P1 | Add six products | One Save per product saves all sizes | All six appeared active with the requested categories, sizes and prices. | PASS |
| P2 | Arabic and English search | Show matching names | شاي and lowercase water each narrowed the list to the matching product. | PASS |
| P3 | Invalid inputs | Reject bad data with clear messages | Blank name and blank size rejected inline. Empty, zero, negative, letters, 1.234 and 99999999999 were refused with the same generic price message. A 512-character name and a second Soap at 123.00 saved and appeared in Selling. | FAIL |
| P4 | Edit large tea | Selling shows 15000.00 | The picker showed كبير at 15,000.00 and صغير at 7,500.50. | PASS |
| P5 | Remove sizes | Show remaining price and preserve a sellable size | Removing أول changed 100.00–350.00 to 350.00. The last size's red X was disabled and gave no explanation. Deleted تجربة under P7. | PASS |
| P6 | Disable and restore Soap | Soap disappears from Selling when off and returns when on | Selling dropped to five products with no Soap. Found Soap under Disabled only, reactivated it, and confirmed six products with Soap back at 4,000.00. | PASS |
| P7 | Delete an unsold product | Clear confirmation, successful removal | The Arabic prompt named تجربة, said deletion was permanent, and offered Cancel. After confirmation the row vanished and a success toast appeared. | PASS |
| P8 | Large price formatting | Group thousands and show two decimals | 85,000.00 matched across Products, Selling, cart line, subtotal and total. Rice showed 12,000.00–55,000.00, and tea retained the .50 in Products and the size picker. Removed the oil from the cart without saving a sale. | PASS |
| P9 | Cashier access | Products are read-only or hidden | Cashier saw all six rows, prices, search and filters. Add, Edit, Disable, Delete and the Actions column were absent. Clicking the Soap row opened no editor. | PASS |
| P10 | Categories at the till | Category selection narrows the selling grid | مشروبات showed only tea. After scrolling the category strip, مواد غذائية showed exactly rice, olive oil and sugar. | PASS |

## 2. Bugs

### Duplicate name can lead to the wrong price at the till
- Severity: Major.
- Screen: Products → Add product → Selling.
- Steps to repeat: Create Soap / Cleaning / Bar at 4000.00. Create a second Soap with a single size at 123.00.
- Expected / Actual: Flag the existing name before saving. Both entries saved, and Selling displayed two Soap cards with different prices. The deletion confirmation also called either entry simply Soap.

### Very long names crowd the table and get cut off in Selling
- Severity: Minor.
- Screen: Products → Add product → Selling.
- Steps to repeat: Paste a 512-character name, add a valid size and price, and save.
- Expected / Actual: Give a useful length limit or keep the full name easy to inspect. The entry saved without a warning, took several lines in the catalogue and was clipped on its selling card.

### Over-limit prices get an unrelated message
- Severity: Minor.
- Screen: Products → Add product.
- Steps to repeat: Enter 99999999999 as the price and press Save.
- Expected / Actual: Explain that the amount exceeds the limit. The message said to enter a positive price with at most two decimals, although this amount is positive and has no decimals. Empty, zero, negative, letters and 1.234 received the same message.

### The last size has a red Delete control that silently does nothing
- Severity: Minor.
- Screen: Products → Edit product.
- Steps to repeat: Save two sizes, remove one, save and reopen. Press the remaining row's red X.
- Expected / Actual: Explain that at least one size is required. The X stayed red, but was disabled and gave no visible explanation. The size and product remained intact.

### Category filters beyond the first four are easy to miss
- Severity: Minor.
- Screen: Selling.
- Steps to repeat: Open Selling with the six planned products at the tested window size.
- Expected / Actual: Make it clear that more categories are available. Three built-in views took most of the initial strip and only مشروبات was visible. The small left chevron revealed مواد غذائية, Cleaning and Drinks.

## 3. Where a user feels lost or annoyed

- Products: The initial icon-only navigation requires guessing or hovering to find the box icon. Category is a free-text field with no visible suggestions, so the owner has to retype a category exactly.
- Product form: The Arabic form calls sizes الأصناف and uses a switch on each size row with no visible label. A worker has to guess what that switch controls. Inline errors recenter the dialog and move the fields and Save button.
- Products: Saves produce identical transient toasts in the bottom-left corner. Stacked success messages make it hard to tell which product each one refers to.
- Product status: Disabling Soap immediately hid the row under Active only. To undo the action I had to discover Disabled only, activate it there, and switch back or leave the page to see it again.
- Selling: Drinks and مشروبات remain distinct category cards because they were entered as distinct names. With a mixed-language catalogue, a worker expecting all drinks in one place needs to check both.

## 4. Good things worth keeping

- One Save stored every size and price for the multi-size products. The list and selling cards show a price range, and the size picker shows the exact price for each choice.
- Product names were easy to find in Arabic and English. The selected category had a visible outline and its count matched the grid.
- The owner can retire and restore a product. The cashier can look up a price without seeing edit actions.

## 5. Not tested, and why

- All P1–P10 checks were exercised. No sales were required. Receipt behavior for edited or disabled products is outside this category.

## 6. Handoff to the next tester

- Shared data folder: %LOCALAPPDATA%\Temp\safqa-cu\shop. Safqa was closed with the window X.
- owner / owner1234 / owner (Admin) / active. Signed in successfully.
- cashier / cashier5678 / cashier (User) / active. Signed in successfully.
- temp1 / tempfinal123 / cashier (User) / off, per the auth handoff.
- owner2 / owner2345 / owner (Admin) / off, per the auth handoff.
- Exactly six active products. Sizes and prices in SYP are below.

  | Product | Category | Sizes and prices |
  | --- | --- | --- |
  | أرز | مواد غذائية | 1 كغ 12000.00, 5 كغ 55000.00 |
  | سكر | مواد غذائية | 1 كغ 9500.00 |
  | شاي | مشروبات | صغير 7500.50, كبير 15000.00 |
  | Water | Drinks | Bottle 2500.00, Pack of 6 13500.00 |
  | Soap | Cleaning | Bar 4000.00 |
  | زيت زيتون | مواد غذائية | 1 لتر 85000.00 |

- All disposable products were deleted, including تجربة, اختبار التحقق, the long-name fixture and the 123.00 duplicate Soap. The required Soap is active.
- Zero sales in all-time History, zero debts, drawer closed with no sessions and no starting cash. Owner cart emptied after a price display check. Cashier cart empty. No sales were made.
- Settings are متجر صفقة, Arabic (RTL) and SYP, as in the auth handoff. No settings edits.
- End state matches the products plan. The selling tester can start with the closed drawer and all six active products.

