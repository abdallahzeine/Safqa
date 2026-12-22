//! Documents: what a receipt, a close-out, a statement and a report say, line by line.
//!
//! A document is a list of lines. The screen draws the lines as they are, and
//! the printer draws the very same lines onto paper. Every builder here is pure: it gets
//! plain data that was already read from the database, the shop's language, and the shop's
//! time zone, and it returns a `Doc`. Reading the data happens in `document_read.rs`.

use chrono::Timelike;
use chrono_tz::Tz;
use serde::Serialize;

use crate::{
    document_format::{currency_label, money_text, money_with_currency, time_text},
    document_texts::{Texts, texts},
    dto::{
        CustomerLedger, CustomerPaymentCreated, DebtStatus, Language, LedgerEntry, LedgerItem,
        Method, RegisterSession, RegisterStatus, RegisterSummary, Sale, SaleItem, SaleReturn,
        SalesReport,
    },
    error::{ApiError, Result},
    money::{Money, format_cents},
    time::{UtcMicros, local_text},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Normal,
    Large,
}

/// One line. On the wire: `{type: "text", text, align, size, bold}`,
/// `{type: "row", label, value, bold}`, `{type: "rule"}` or `{type: "gap"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Line {
    Text {
        text: String,
        align: Align,
        size: Size,
        bold: bool,
    },
    /// The label sits at the start side of the line, the value at the end side.
    Row {
        label: String,
        value: String,
        bold: bool,
    },
    /// A dashed line.
    Rule,
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Doc {
    pub lines: Vec<Line>,
}

/// The shop's own words: its name and the lines printed above and below a document.
pub struct ShopText {
    pub name: String,
    pub header: String,
    pub footer: String,
}

/// The lines the owner typed into a header or footer: one per line, trimmed, empty ones skipped.
/// Every document prints these as separate lines.
fn typed_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// A sale with what a receipt needs besides the sale itself.
pub struct ReceiptSale<'a> {
    pub sale: &'a Sale,
    /// Who rang it up, as saved with the sale (or today's name for an older sale).
    pub cashier: Option<&'a str>,
    /// The customer who owes the unpaid part, when there is one.
    pub customer: Option<&'a str>,
    /// What was paid when the sale was rung up. Debt collections that came later are not in
    /// it, so a reprint reads exactly like the first print.
    pub paid: Money,
}

// Collects lines in order, and writes amounts in the shop's currency.
struct Builder {
    lines: Vec<Line>,
    language: Language,
    // The shop's currency as this document's language names it ("SYP", "ل.س").
    currency: String,
}

impl Builder {
    // `currency` is the saved currency setting; an empty one reads as SYP.
    fn new(language: Language, currency: &str) -> Self {
        Self {
            lines: Vec::new(),
            language,
            currency: currency_label(currency, language),
        }
    }

    // A wire amount with the currency, for a total-type line. Item and statement entry lines
    // stay bare numbers (`money_text`) so they never wrap on narrow paper.
    fn money(&self, wire: &str) -> String {
        money_with_currency(wire, &self.currency, self.language)
    }

    fn text(&mut self, text: &str, align: Align, size: Size, bold: bool) {
        self.lines.push(Line::Text {
            text: text.to_owned(),
            align,
            size,
            bold,
        });
    }

    fn row(&mut self, label: impl Into<String>, value: impl Into<String>, bold: bool) {
        self.lines.push(Line::Row {
            label: label.into(),
            value: value.into(),
            bold,
        });
    }

    fn rule(&mut self) {
        self.lines.push(Line::Rule);
    }

    // A centered, normal-size line for each non-empty line of `text`.
    fn centered(&mut self, text: &str, bold: bool) {
        for line in typed_lines(text) {
            self.text(line, Align::Center, Size::Normal, bold);
        }
    }

    // The shop name, large, and its header line (not repeated when it is the shop name).
    fn head(&mut self, shop: &ShopText) {
        let name = shop.name.trim();
        self.text(name, Align::Center, Size::Large, true);
        if shop.header.trim() != name {
            self.centered(&shop.header, false);
        }
    }

    // A rule and the footer; nothing at all when the shop has no footer.
    fn foot(&mut self, shop: &ShopText) {
        if !shop.footer.trim().is_empty() {
            self.rule();
            self.centered(&shop.footer, false);
        }
    }

    fn finish(self) -> Doc {
        Doc { lines: self.lines }
    }
}

fn variant_label(product: &str, variant: &str) -> String {
    let variant = variant.trim();
    if variant.is_empty() {
        product.to_owned()
    } else {
        format!("{product} ({variant})")
    }
}

// "Soap (Bar) × 3"
fn quantity_label(product: &str, variant: &str, quantity: impl std::fmt::Display) -> String {
    format!("{} × {quantity}", variant_label(product, variant))
}

// "Soap (Bar)", then "2 × 3.00" with the line's value at the end.
fn item_lines(b: &mut Builder, item: &SaleItem, quantity: u32, value: Money) {
    b.text(
        &variant_label(&item.product_name, &item.variant_name),
        Align::Start,
        Size::Normal,
        false,
    );
    b.row(
        format!("{quantity} × {}", money_text(&item.unit_price.to_string())),
        money_text(&value.to_string()),
        false,
    );
}

// "Soap (Bar)", then "2 × 3.00", with how many of them came back at the end when any did.
fn goods_lines(b: &mut Builder, t: &Texts, item: &LedgerItem) {
    b.text(
        &variant_label(&item.product_name, &item.variant_name),
        Align::Start,
        Size::Normal,
        false,
    );
    let bought = format!(
        "{} × {}",
        item.quantity,
        money_text(&item.unit_price.to_string())
    );
    if item.returned_quantity == 0 {
        b.text(&bought, Align::Start, Size::Normal, false);
    } else {
        b.row(
            bought,
            format!("{}: {}", t.came_back, item.returned_quantity),
            false,
        );
    }
}

fn paid_text(t: &Texts, method: Method) -> &'static str {
    match method {
        Method::Cash => t.paid_cash,
        Method::Card => t.paid_card,
        Method::Other => t.paid_other,
    }
}

pub fn receipt_doc(
    receipt: &ReceiptSale<'_>,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
) -> Result<Doc> {
    let sale = receipt.sale;
    let t = texts(language);
    let mut b = Builder::new(language, currency);
    b.head(shop);
    if sale.is_cancelled {
        b.text(t.cancelled, Align::Center, Size::Normal, true);
    }
    b.row(t.order, format!("#{}", sale.order_number), false);
    b.row(t.date, time_text(sale.occurred_at, zone)?, false);
    if let Some(cashier) = receipt.cashier {
        b.row(t.cashier, cashier, false);
    }
    b.rule();
    for item in &sale.items {
        item_lines(&mut b, item, item.quantity, item.line_total);
    }
    b.rule();
    b.row(t.total, b.money(&sale.total.to_string()), true);

    // What each method paid at checkout, the cash handed over and its change, then the rest.
    if receipt.paid != Money::ZERO {
        b.row(
            paid_text(t, sale.method),
            b.money(&receipt.paid.to_string()),
            false,
        );
    }
    if let (Method::Cash, Some(received), Some(change)) =
        (sale.method, sale.cash_received, sale.change)
    {
        b.row(t.cash_received, b.money(&received.to_string()), false);
        b.row(t.change, b.money(&change.to_string()), false);
    }
    let owed_cents = i128::from(sale.total.cents()) - i128::from(receipt.paid.cents());
    if owed_cents > 0 {
        let owed_by = receipt.customer.map_or_else(
            || t.owed_by.to_owned(),
            |name| format!("{} {name}", t.owed_by),
        );
        b.row(owed_by, b.money(&format_cents(owed_cents)), false);
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn closeout_doc(
    session: &RegisterSession,
    summary: &RegisterSummary,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
) -> Result<Doc> {
    let t = texts(language);
    let name = |user: &Option<String>| user.clone().unwrap_or_else(|| "-".to_owned());
    let mut b = Builder::new(language, currency);
    b.head(shop);
    // A drawer still open prints the owner's mid-shift check. Its title says so, so it is not
    // taken for the closing report.
    let title = match session.status {
        RegisterStatus::Open => t.closeout_open_title,
        RegisterStatus::Closed => t.closeout_title,
    };
    b.text(title, Align::Center, Size::Normal, true);
    b.rule();
    b.row(
        t.opened,
        time_text(session.opened_at, zone)?,
        false,
    );
    b.row(t.opened_by, name(&session.opened_by_username), false);
    if let (RegisterStatus::Closed, Some(closed_at)) = (session.status, session.closed_at) {
        b.row(t.closed, time_text(closed_at, zone)?, false);
        b.row(t.closed_by, name(&session.closed_by_username), false);
    }
    b.rule();
    b.row(t.start, b.money(&summary.opening), false);
    if let Some(difference) = &session.opening_difference {
        b.row(t.opening_difference, b.money(difference), false);
    }
    b.row(t.cash_sales, b.money(&summary.sales_cash_total), false);
    b.row(
        t.cash_debt_payments,
        b.money(&summary.debt_cash_total),
        false,
    );
    b.row(t.cash_in, b.money(&summary.cash_in_total), false);
    b.row(t.cash_out, b.money(&summary.cash_out_total), false);
    b.rule();
    b.row(t.should_have, b.money(&summary.expected), false);
    // An open drawer has no count and no difference yet.
    if let Some(counted) = &summary.counted {
        b.row(t.counted, b.money(counted), false);
    }
    if let Some(difference) = &summary.difference {
        b.row(t.difference, b.money(difference), true);
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn statement_doc(
    ledger: &CustomerLedger,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new(language, currency);
    b.head(shop);
    b.text(t.statement_title, Align::Center, Size::Normal, true);
    b.row(t.customer, ledger.customer_name.as_str(), false);
    if let Some(phone) = &ledger.customer_phone {
        b.row(t.phone, phone.as_str(), false);
    }
    b.rule();
    for entry in &ledger.entries {
        match entry {
            LedgerEntry::Debt {
                amount,
                status,
                occurred_at,
                order_number,
                items,
                ..
            } => {
                let kind = if *status == DebtStatus::Cancelled {
                    t.debt_cancelled
                } else {
                    t.debt
                };
                let label = statement_label(*occurred_at, kind, *order_number, language, zone)?;
                b.row(label, money_text(&amount.to_string()), false);
                for item in items {
                    goods_lines(&mut b, t, item);
                }
            }
            LedgerEntry::Return {
                amount,
                occurred_at,
                order_number,
                is_cancel,
                ..
            } => {
                let kind = if *is_cancel {
                    t.debt_cancelled_sale
                } else {
                    t.debt_return
                };
                let label =
                    statement_label(*occurred_at, kind, Some(*order_number), language, zone)?;
                // A return lowers what the customer owes, so it reads as a reduction.
                b.row(label, money_text(&format!("-{amount}")), false);
            }
            LedgerEntry::Payment {
                amount,
                occurred_at,
                reversed_at,
                ..
            } => {
                b.row(
                    format!(
                        "{} {}",
                        time_text(*occurred_at, zone)?,
                        if reversed_at.is_some() {
                            t.payment_reversed
                        } else {
                            t.payment
                        }
                    ),
                    money_text(&amount.to_string()),
                    false,
                );
            }
        }
    }
    b.rule();
    // The totals come with the ledger, so every view of the account prints the same numbers.
    // The entries above are bare numbers; the totals say which currency they are in.
    b.row(t.total_debts, b.money(&ledger.total_debts), false);
    b.row(t.total_paid, b.money(&ledger.total_paid), false);
    b.row(t.total_returned, b.money(&ledger.total_returned), false);
    b.row(t.owes_now, b.money(&ledger.total_remaining), true);
    b.foot(shop);
    Ok(b.finish())
}

/// "22/11/2026 13:00 Debt #3". Arabic words before "#3" would draw it as "3#", so in Arabic the
/// order number is isolated left-to-right (U+2066 … U+2069, both invisible).
fn statement_label(
    at: UtcMicros,
    kind: &str,
    order_number: Option<u64>,
    language: Language,
    zone: Tz,
) -> Result<String> {
    let mut label = format!("{} {kind}", time_text(at, zone)?);
    if let Some(number) = order_number {
        label.push_str(&match language {
            Language::Ar => format!(" \u{2066}#{number}\u{2069}"),
            Language::En => format!(" #{number}"),
        });
    }
    Ok(label)
}

/// One debt a payment went to: the order it came from (none for a manual debt) and how much of
/// the payment it took.
pub struct PaidDebt {
    pub order_number: Option<u64>,
    pub amount: Money,
}

/// What a payment receipt can say about what is still owed.
pub enum ReceiptBalance {
    /// What the customer owed in all, before and after the payment (money text).
    Customer { before: String, after: String },
    /// What the one debt the payment was made on had left after it.
    Debt { after: Money },
    /// Not known any more, so the receipt says nothing rather than a wrong number.
    Unknown,
}

/// One payment from a customer: made over several debts or on one, with the name of who took it.
pub struct PaymentReceipt {
    pub customer_name: String,
    pub customer_phone: Option<String>,
    pub occurred_at: UtcMicros,
    /// Who took the payment, by the name they have today.
    pub cashier: Option<String>,
    /// The debts it paid, oldest first.
    pub debts: Vec<PaidDebt>,
    pub amount: Money,
    pub method: Method,
    pub balance: ReceiptBalance,
}

impl PaymentReceipt {
    /// The receipt of a payment saved by `customer_payment_create`, as it was when it was made.
    pub fn of_customer_payment(payment: &CustomerPaymentCreated, cashier: Option<String>) -> Self {
        Self {
            customer_name: payment.customer_name.clone(),
            customer_phone: payment.customer_phone.clone(),
            occurred_at: payment.occurred_at,
            cashier,
            debts: payment
                .payments
                .iter()
                .map(|line| PaidDebt {
                    order_number: line.order_number,
                    amount: line.amount,
                })
                .collect(),
            amount: payment.amount,
            method: payment.method,
            balance: ReceiptBalance::Customer {
                before: payment.balance_before.clone(),
                after: payment.balance_after.clone(),
            },
        }
    }
}

fn method_name(t: &Texts, method: Method) -> &'static str {
    match method {
        Method::Cash => t.cash,
        Method::Card => t.card,
        Method::Other => t.other,
    }
}

/// "Order #12". In Arabic the number is isolated left-to-right (U+2066 … U+2069, both invisible),
/// or the words before it would draw it as "12#".
fn order_label(t: &Texts, number: u64, language: Language) -> String {
    match language {
        Language::Ar => format!("{} \u{2066}#{number}\u{2069}", t.order),
        Language::En => format!("{} #{number}", t.order),
    }
}

/// What one customer payment says: who paid and who took it, each debt it went to and how much,
/// the total with its method, and what is still owed (the customer's balance before and after for
/// a payment made over several debts, what the debt had left for one made on one debt, nothing
/// when that is not known). The amounts on the total lines carry the currency; each debt's amount
/// is a bare number so it never wraps.
pub fn payment_receipt_doc(
    receipt: &PaymentReceipt,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new(language, currency);
    b.head(shop);
    b.text(t.payment_receipt, Align::Center, Size::Normal, true);
    b.row(t.date, time_text(receipt.occurred_at, zone)?, false);
    if let Some(cashier) = &receipt.cashier {
        b.row(t.cashier, cashier.as_str(), false);
    }
    b.row(t.customer, receipt.customer_name.as_str(), false);
    if let Some(phone) = &receipt.customer_phone {
        b.row(t.phone, phone.as_str(), false);
    }
    b.rule();
    for debt in &receipt.debts {
        let label = match debt.order_number {
            Some(number) => order_label(t, number, language),
            None => t.manual_debt.to_owned(),
        };
        b.row(label, money_text(&debt.amount.to_string()), false);
    }
    b.rule();
    b.row(t.amount_paid, b.money(&receipt.amount.to_string()), true);
    b.row(t.payment_method, method_name(t, receipt.method), false);
    match &receipt.balance {
        ReceiptBalance::Customer { before, after } => {
            b.row(t.balance_before, b.money(before), false);
            b.row(t.balance_after, b.money(after), true);
        }
        ReceiptBalance::Debt { after } => {
            b.row(t.debt_left, b.money(&after.to_string()), true);
        }
        ReceiptBalance::Unknown => {}
    }
    b.foot(shop);
    Ok(b.finish())
}

/// One saved return: who made it and the customer, as saved with it.
pub struct ReturnReceipt<'a> {
    pub sale: &'a Sale,
    pub entry: &'a SaleReturn,
    pub cashier: Option<&'a str>,
    pub customer: Option<&'a str>,
}

pub fn return_doc(
    receipt: &ReturnReceipt<'_>,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
) -> Result<Doc> {
    let (sale, entry) = (receipt.sale, receipt.entry);
    let t = texts(language);
    let mut b = Builder::new(language, currency);
    b.head(shop);
    b.text(t.return_receipt, Align::Center, Size::Normal, true);
    if entry.is_cancel {
        b.text(t.cancelled, Align::Center, Size::Normal, true);
    }
    b.row(t.order, format!("#{}", sale.order_number), false);
    b.row(t.date, time_text(entry.occurred_at, zone)?, false);
    if let Some(cashier) = receipt.cashier {
        b.row(t.cashier, cashier, false);
    }
    if let Some(customer) = receipt.customer {
        b.row(t.customer, customer, false);
    }
    b.centered(&entry.reason, false);
    b.rule();
    for line in &entry.lines {
        let item = sale
            .items
            .iter()
            .find(|item| item.id == line.item_id)
            .ok_or_else(ApiError::internal)?;
        item_lines(&mut b, item, line.quantity, line.value);
    }
    b.rule();
    b.row(t.return_value, b.money(&entry.total.to_string()), true);
    for (label, amount) in [
        (t.debt_reduced, entry.debt_reduced),
        (t.refund_cash, entry.refund_cash),
        (t.refund_card, entry.refund_card),
        (t.refund_other, entry.refund_other),
    ] {
        if amount != Money::ZERO {
            b.row(label, b.money(&amount.to_string()), false);
        }
    }
    b.foot(shop);
    Ok(b.finish())
}

fn period_name(label: &str, t: &Texts) -> &'static str {
    match label {
        "today" => t.today,
        "this_week" => t.this_week,
        "this_month" => t.this_month,
        "custom" => t.custom_range,
        "shift" => t.shift,
        _ => t.all_time,
    }
}

// A report bound as a shop date, with the time when it is not at midnight. `to` is the last
// instant inside the report.
fn bound_text(wire: &str, last: bool, zone: Tz) -> Result<Option<String>> {
    if wire.is_empty() {
        return Ok(None);
    }
    let at = UtcMicros::parse(wire)?;
    let edge = if last {
        UtcMicros::new(at.value().checked_add(1).ok_or_else(ApiError::internal)?)?
    } else {
        at
    };
    let local = edge.datetime()?.with_timezone(&zone);
    let midnight = local.hour() == 0 && local.minute() == 0 && local.second() == 0
        && local.nanosecond() == 0;
    Ok(Some(local_text(
        at,
        zone,
        if midnight { "%d/%m/%Y" } else { "%d/%m/%Y %H:%M" },
    )?))
}

// "3 (12,000.00 SYP)": how many, and what they came to.
fn count_and_money(b: &Builder, count: u64, total: &str) -> String {
    format!("{count} ({})", b.money(total))
}

fn non_zero(amount: &str) -> bool {
    amount.bytes().any(|digit| matches!(digit, b'1'..=b'9'))
}

pub fn report_doc(
    report: &SalesReport,
    shop: &ShopText,
    language: Language,
    currency: &str,
    zone: Tz,
    printed_at: UtcMicros,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new(language, currency);
    b.head(shop);
    b.text(t.report_title, Align::Center, Size::Normal, true);
    b.text(
        period_name(&report.period_label, t),
        Align::Center,
        Size::Normal,
        false,
    );
    if let Some(from) = bound_text(&report.from_date, false, zone)? {
        b.row(t.from, from, false);
    }
    if let Some(to) = bound_text(&report.to_date, true, zone)? {
        b.row(t.to, to, false);
    }
    b.row(t.printed, time_text(printed_at, zone)?, false);
    if let Some(cashier) = &report.cashier {
        b.row(t.cashier, cashier.username.as_str(), false);
    }
    if let Some(shift) = &report.shift {
        let opener = shift.opened_by_username.as_deref().unwrap_or("-");
        b.row(t.shift, format!("#{} · {opener}", shift.id.value()), false);
    }
    b.rule();
    b.row(t.total_sales, b.money(&report.summary.total_sales), true);
    b.row(t.orders, report.summary.order_count.to_string(), false);
    b.row(
        t.items_sold,
        report.summary.total_items_sold.to_string(),
        false,
    );
    b.row(
        t.average_order,
        b.money(&report.summary.average_order),
        false,
    );
    b.rule();
    b.row(t.cash, b.money(&report.split.cash), false);
    b.row(t.card, b.money(&report.split.card), false);
    // "Other" only shows when something was paid that way (old imported sales).
    if non_zero(&report.split.other) {
        b.row(t.other, b.money(&report.split.other), false);
    }
    b.row(t.pay_later, b.money(&report.split.pay_later), false);
    b.row(
        t.collected_from_debts,
        b.money(&report.collections.total),
        false,
    );
    b.rule();
    b.row(t.return_count, report.returns.count.to_string(), false);
    b.row(t.return_value, b.money(&report.returns.total), false);
    b.row(t.debt_reduced, b.money(&report.returns.debt_reduced), false);
    b.row(t.refund_cash, b.money(&report.returns.cash), false);
    b.row(t.refund_card, b.money(&report.returns.card), false);
    if non_zero(&report.returns.other) {
        b.row(t.refund_other, b.money(&report.returns.other), false);
    }
    b.row(
        t.cancelled_orders,
        count_and_money(&b, report.cancelled.count, &report.cancelled.total),
        false,
    );
    b.row(t.net_sales, b.money(&report.net_sales), true);
    b.row(
        t.manual_debts,
        count_and_money(&b, report.manual_debts.count, &report.manual_debts.total),
        false,
    );
    if !report.by_cashier.is_empty() {
        b.rule();
        b.text(t.by_cashier, Align::Center, Size::Normal, true);
        for person in &report.by_cashier {
            b.text(
                person.username.as_deref().unwrap_or("-"),
                Align::Start,
                Size::Normal,
                true,
            );
            b.row(
                t.sales,
                count_and_money(&b, person.order_count, &person.total_sales),
                false,
            );
            if person.return_count > 0 {
                b.row(
                    t.return_count,
                    count_and_money(&b, person.return_count, &person.returns_total),
                    false,
                );
            }
            b.row(t.cash_taken, b.money(&person.cash_taken), false);
            b.row(t.card_taken, b.money(&person.card_taken), false);
            if non_zero(&person.cash_refunded) {
                b.row(t.refund_cash, b.money(&person.cash_refunded), false);
            }
            if non_zero(&person.card_refunded) {
                b.row(t.refund_card, b.money(&person.card_refunded), false);
            }
        }
    }
    if !report.best_sellers.is_empty() {
        b.rule();
        b.text(t.top_items, Align::Center, Size::Normal, true);
        for item in &report.best_sellers {
            b.row(
                quantity_label(&item.product_name, &item.variant_name, item.quantity_sold),
                money_text(&item.revenue),
                false,
            );
        }
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn test_doc(
    shop_name: &str,
    language: Language,
    now: UtcMicros,
    zone: Tz,
    paper_width: &str,
) -> Result<Doc> {
    let t = texts(language);
    // The test print has no amounts, so it needs no currency.
    let mut b = Builder::new(language, "");
    b.text(shop_name.trim(), Align::Center, Size::Large, true);
    b.text(t.test_print, Align::Center, Size::Normal, true);
    b.row(t.date, time_text(now, zone)?, false);
    b.row(
        t.paper_width,
        format!("{paper_width} {}", t.millimeters),
        false,
    );
    Ok(b.finish())
}
