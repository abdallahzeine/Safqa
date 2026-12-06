//! Documents: what a receipt, a close-out, a statement and a report say, line by line.
//!
//! A document is a list of lines. The screen draws the lines as they are, and (step 5.2)
//! the printer draws the very same lines onto paper. Every builder here is pure: it gets
//! plain data that was already read from the database, the shop's language, and the PC's
//! clock offset, and it returns a `Doc`. Reading the data happens in `document_read.rs`.

use chrono::NaiveDate;
use serde::Serialize;

use crate::{
    document_format::{money_text, time_text},
    document_texts::{Texts, texts},
    dto::{
        CustomerLedger, DebtStatus, Language, LedgerEntry, Method, RegisterSession, RegisterStatus,
        RegisterSummary, Sale, SaleReturn, SalesReport,
    },
    error::Result,
    money::{Money, format_cents},
    time::{Period, UtcMicros},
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

/// A sale with what a receipt needs besides the sale itself.
pub struct ReceiptSale<'a> {
    pub sale: &'a Sale,
    /// The customer who owes the unpaid part, when there is one.
    pub customer: Option<&'a str>,
    /// What was paid when the sale was rung up. Debt collections that came later are not in
    /// it, so a reprint reads exactly like the first print.
    pub paid: Money,
}

// Collects lines in order.
struct Builder {
    lines: Vec<Line>,
}

impl Builder {
    fn new() -> Self {
        Self { lines: Vec::new() }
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
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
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

fn method_text(t: &Texts, method: Method) -> &'static str {
    match method {
        Method::Cash => t.cash,
        Method::Card => t.card,
        Method::Other => t.other,
    }
}

pub fn receipt_doc(
    receipt: &ReceiptSale<'_>,
    shop: &ShopText,
    language: Language,
    utc_offset_minutes: i32,
) -> Result<Doc> {
    let sale = receipt.sale;
    let t = texts(language);
    let mut b = Builder::new();
    b.head(shop);
    if sale.is_cancelled {
        b.text(t.cancelled, Align::Center, Size::Normal, true);
    }
    b.row(t.order, format!("#{}", sale.order_number), false);
    b.row(
        t.date,
        time_text(sale.occurred_at, utc_offset_minutes)?,
        false,
    );
    if let Some(cashier) = &sale.created_by_username {
        b.row(t.cashier, cashier.as_str(), false);
    }
    b.rule();
    for item in &sale.items {
        b.row(
            quantity_label(&item.product_name, &item.variant_name, item.quantity),
            money_text(&item.line_total.to_string()),
            false,
        );
    }
    b.rule();
    b.row(t.total, money_text(&sale.total.to_string()), true);

    let paid = money_text(&receipt.paid.to_string());
    let owed_cents = i128::from(sale.total.cents()) - i128::from(receipt.paid.cents());
    let cash_taken = match (sale.method, sale.cash_received, sale.change) {
        (Method::Cash, Some(received), Some(change)) => Some((
            money_text(&received.to_string()),
            money_text(&change.to_string()),
        )),
        _ => None,
    };
    if owed_cents > 0 {
        // Pay later or part now: what was paid, then who owes the rest.
        b.row(t.paid, paid, false);
        if let Some((received, change)) = cash_taken {
            b.row(t.cash_received, received, false);
            b.row(t.change, change, false);
        }
        let owed_by = receipt.customer.map_or_else(
            || t.owed_by.to_owned(),
            |name| format!("{} {name}", t.owed_by),
        );
        b.row(owed_by, money_text(&format_cents(owed_cents)), false);
    } else if let Some((received, change)) = cash_taken {
        b.row(t.cash_received, received, false);
        b.row(t.change, change, false);
    } else {
        b.row(method_text(t, sale.method), paid, false);
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn closeout_doc(
    session: &RegisterSession,
    summary: &RegisterSummary,
    shop: &ShopText,
    language: Language,
    utc_offset_minutes: i32,
) -> Result<Doc> {
    let t = texts(language);
    let name = |user: &Option<String>| user.clone().unwrap_or_else(|| "-".to_owned());
    let mut b = Builder::new();
    b.head(shop);
    b.text(t.closeout_title, Align::Center, Size::Normal, true);
    b.rule();
    b.row(
        t.opened,
        time_text(session.opened_at, utc_offset_minutes)?,
        false,
    );
    b.row(t.opened_by, name(&session.opened_by_username), false);
    if let (RegisterStatus::Closed, Some(closed_at)) = (session.status, session.closed_at) {
        b.row(t.closed, time_text(closed_at, utc_offset_minutes)?, false);
        b.row(t.closed_by, name(&session.closed_by_username), false);
    }
    b.rule();
    b.row(t.start, money_text(&summary.opening), false);
    if let Some(difference) = &session.opening_difference {
        b.row(t.opening_difference, money_text(difference), false);
    }
    b.row(t.cash_sales, money_text(&summary.sales_cash_total), false);
    b.row(
        t.cash_debt_payments,
        money_text(&summary.debt_cash_total),
        false,
    );
    b.row(t.cash_in, money_text(&summary.cash_in_total), false);
    b.row(t.cash_out, money_text(&summary.cash_out_total), false);
    b.rule();
    b.row(t.should_have, money_text(&summary.expected), false);
    // An open drawer has no count and no difference yet.
    if let Some(counted) = &summary.counted {
        b.row(t.counted, money_text(counted), false);
    }
    if let Some(difference) = &summary.difference {
        b.row(t.difference, money_text(difference), true);
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn statement_doc(
    ledger: &CustomerLedger,
    shop: &ShopText,
    language: Language,
    utc_offset_minutes: i32,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new();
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
                ..
            } => {
                let kind = if *status == DebtStatus::Cancelled {
                    t.debt_cancelled
                } else {
                    t.debt
                };
                let mut label = format!("{} {kind}", time_text(*occurred_at, utc_offset_minutes)?);
                if let Some(number) = order_number {
                    // Arabic words before "#3" would draw it as "3#", so in Arabic it is
                    // isolated left-to-right (U+2066 … U+2069, both invisible).
                    label.push_str(&match language {
                        Language::Ar => format!(" \u{2066}#{number}\u{2069}"),
                        Language::En => format!(" #{number}"),
                    });
                }
                b.row(label, money_text(&amount.to_string()), false);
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
                        time_text(*occurred_at, utc_offset_minutes)?,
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
    b.row(t.owes_now, money_text(&ledger.total_remaining), true);
    b.foot(shop);
    Ok(b.finish())
}

fn report_period(label: &str, period: &Period, t: &Texts) -> String {
    let day = |value: Option<&str>| {
        NaiveDate::parse_from_str(value?, "%Y-%m-%d")
            .ok()
            .map(|date| date.format("%d/%m/%Y").to_string())
    };
    match label {
        "today" => t.today.to_owned(),
        "this_week" => t.this_week.to_owned(),
        "this_month" => t.this_month.to_owned(),
        "custom" => match (
            day(period.from_date.as_deref()),
            day(period.to_date.as_deref()),
        ) {
            (Some(from), Some(to)) => format!("{} {from} {} {to}", t.range_from, t.range_to),
            _ => t.custom_range.to_owned(),
        },
        _ => t.all_time.to_owned(),
    }
}

pub fn return_doc(
    sale: &Sale,
    entry: &SaleReturn,
    customer: Option<&str>,
    shop: &ShopText,
    language: Language,
    offset: i32,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new();
    b.head(shop);
    b.text(t.return_receipt, Align::Center, Size::Normal, true);
    if entry.is_cancel {
        b.text(t.cancelled, Align::Center, Size::Normal, true);
    }
    b.row(t.order, format!("#{}", sale.order_number), false);
    b.row(t.date, time_text(entry.occurred_at, offset)?, false);
    if let Some(customer) = customer {
        b.row(t.customer, customer, false);
    }
    b.centered(&entry.reason, false);
    b.rule();
    for line in &entry.lines {
        let item = sale
            .items
            .iter()
            .find(|item| item.id == line.item_id)
            .ok_or_else(crate::error::ApiError::internal)?;
        b.row(
            quantity_label(&item.product_name, &item.variant_name, line.quantity),
            money_text(&line.value.to_string()),
            false,
        );
    }
    b.rule();
    b.row(t.return_value, money_text(&entry.total.to_string()), true);
    for (label, amount) in [
        (t.debt_reduced, entry.debt_reduced),
        (t.refund_cash, entry.refund_cash),
        (t.refund_card, entry.refund_card),
        (t.refund_other, entry.refund_other),
    ] {
        if amount != Money::ZERO {
            b.row(label, money_text(&amount.to_string()), false);
        }
    }
    b.foot(shop);
    Ok(b.finish())
}

pub fn report_doc(
    report: &SalesReport,
    period: &Period,
    shop: &ShopText,
    language: Language,
) -> Result<Doc> {
    let t = texts(language);
    let period = report_period(&report.period_label, period, t);
    let mut b = Builder::new();
    b.head(shop);
    b.text(t.report_title, Align::Center, Size::Normal, true);
    b.text(&period, Align::Center, Size::Normal, false);
    b.rule();
    b.row(t.total_sales, money_text(&report.summary.total_sales), true);
    b.row(t.orders, report.summary.order_count.to_string(), false);
    b.row(
        t.average_order,
        money_text(&report.summary.average_order),
        false,
    );
    b.rule();
    b.row(t.cash, money_text(&report.split.cash), false);
    b.row(t.card, money_text(&report.split.card), false);
    // "Other" only shows when something was paid that way (old imported sales).
    if report
        .split
        .other
        .bytes()
        .any(|digit| matches!(digit, b'1'..=b'9'))
    {
        b.row(t.other, money_text(&report.split.other), false);
    }
    b.row(t.pay_later, money_text(&report.split.pay_later), false);
    b.row(
        t.collected_from_debts,
        money_text(&report.collections.total),
        false,
    );
    b.rule();
    b.row(t.return_count, report.returns.count.to_string(), false);
    b.row(t.return_value, money_text(&report.returns.total), false);
    b.row(
        t.debt_reduced,
        money_text(&report.returns.debt_reduced),
        false,
    );
    b.row(t.refund_cash, money_text(&report.returns.cash), false);
    b.row(t.refund_card, money_text(&report.returns.card), false);
    if report.returns.other != "0.00" {
        b.row(t.refund_other, money_text(&report.returns.other), false);
    }
    b.row(
        t.cancelled_orders,
        format!(
            "{} ({})",
            report.cancelled.count,
            money_text(&report.cancelled.total)
        ),
        false,
    );
    b.row(t.net_sales, money_text(&report.net_sales), true);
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
    utc_offset_minutes: i32,
    paper_width: &str,
) -> Result<Doc> {
    let t = texts(language);
    let mut b = Builder::new();
    b.text(shop_name.trim(), Align::Center, Size::Large, true);
    b.text(t.test_print, Align::Center, Size::Normal, true);
    b.row(t.date, time_text(now, utc_offset_minutes)?, false);
    b.row(
        t.paper_width,
        format!("{paper_width} {}", t.millimeters),
        false,
    );
    Ok(b.finish())
}
