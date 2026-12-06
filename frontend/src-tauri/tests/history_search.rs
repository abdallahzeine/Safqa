//! Step 1.4: History search by customer name. See FIX-PLAN.md, section 7, "1.4".
//!
//! One shop with 14 sales (Soap, 100.00 each, drawer open):
//!   #1 cash            #2 pay later "محمد"   #3 pay later "Sara"   #4 card
//!   #5 #6 #7 sold by the cashier (username "cashier"), cash
//!   #8 to #14 cash, by the owner
//! No customer name and no username except "cashier" holds the digit 4 or the word "cashier".

mod common;

use common::Shop;
use serde_json::json;

// The shop above. Sales are made in order, so the order numbers are 1 to 14.
fn shop_with_fourteen_sales() -> Shop {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    let soap = shop.product("Soap", &[("Standard", "100.00")])[0];
    shop.open_drawer("500.00");
    let line = [(soap, 1, "100.00")];

    shop.sell(&line, "100.00", "cash", None); // #1
    shop.sell(&line, "0.00", "cash", Some("محمد")); // #2
    shop.sell(&line, "0.00", "cash", Some("Sara")); // #3
    shop.sell(&line, "100.00", "card", None); // #4

    shop.login("cashier", "password2");
    for _ in 5..=7 {
        shop.sell(&line, "100.00", "cash", None); // #5 #6 #7
    }
    shop.login(common::OWNER, common::OWNER_PASSWORD);

    for _ in 8..=14 {
        shop.sell(&line, "100.00", "cash", None); // #8 to #14
    }
    shop
}

// The order numbers History shows for this search, smallest first.
fn found(shop: &mut Shop, search: &str) -> Vec<u64> {
    let sales = shop
        .call("sales_list", json!({"search": search}))
        .expect("sales_list");
    let mut numbers: Vec<u64> = sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .map(|sale| sale["order_number"].as_u64().expect("order number"))
        .collect();
    numbers.sort_unstable();
    numbers
}

// 1. A customer's name finds the sale that became his debt.
#[test]
fn searching_an_arabic_customer_name_finds_only_his_sale() {
    let mut shop = shop_with_fourteen_sales();

    assert_eq!(found(&mut shop, "محمد"), vec![2]);
}

// 2. The match ignores capital letters: "sara" finds the sale for "Sara".
#[test]
fn searching_a_customer_name_ignores_capital_letters() {
    let mut shop = shop_with_fourteen_sales();

    assert_eq!(found(&mut shop, "sara"), vec![3]);
}

// 3. Order numbers still match: "4" finds #4 and #14, nothing else.
#[test]
fn searching_a_number_still_finds_order_numbers() {
    let mut shop = shop_with_fourteen_sales();

    assert_eq!(found(&mut shop, "4"), vec![4, 14]);
}

// 4. The cashier's name still finds the sales that cashier made.
#[test]
fn searching_a_cashier_name_still_finds_that_cashiers_sales() {
    let mut shop = shop_with_fourteen_sales();

    assert_eq!(found(&mut shop, "cashier"), vec![5, 6, 7]);
}
