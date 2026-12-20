//! Pure fixed-width receipt and statement text formatting.
#![cfg(windows)]

use chrono_tz::Tz;

use crate::{
    documents::typed_lines,
    dto::{CustomerLedger, DebtStatus, LedgerEntry, Method},
    error::Result,
    time::{UtcMicros, local_text},
};

pub(crate) const RECEIPT_WIDTH: usize = 32;

pub(crate) fn compose_debt_statement(
    ledger: &CustomerLedger,
    [shop, header, footer]: [&str; 3],
    generated_at: UtcMicros,
    zone: Tz,
) -> Result<String> {
    let mut text = String::new();
    let separator = "=".repeat(RECEIPT_WIDTH) + "\n";
    let subsection = "-".repeat(RECEIPT_WIDTH) + "\n";

    receipt_title(&mut text, shop, header);
    receipt_centered(&mut text, "CUSTOMER STATEMENT");
    text.push_str(&separator);
    statement_row(&mut text, "Customer:", &ledger.customer_name);
    if let Some(phone) = &ledger.customer_phone {
        statement_row(&mut text, "Phone:", phone);
    }
    statement_row(&mut text, "Generated:", &receipt_minute(generated_at, zone)?);
    text.push_str(&subsection);

    if ledger.debt_count > 0 {
        receipt_centered(&mut text, "DEBTS");
        for entry in &ledger.entries {
            let LedgerEntry::Debt {
                amount,
                remaining_balance,
                status,
                occurred_at,
                order_number,
                notes,
                ..
            } = entry
            else {
                continue;
            };
            let mut date = local_text(*occurred_at, zone, "%Y-%m-%d")?;
            if let Some(number) = order_number {
                date.push_str(&format!(" #{number}"));
            }
            statement_row(&mut text, &date, &amount.to_string());
            let notes = notes.trim();
            if !notes.is_empty() {
                statement_lines(&mut text, &format!("Note: {notes}"));
            }
            let status = match status {
                DebtStatus::Open => "open",
                DebtStatus::Paid => "paid",
                DebtStatus::Cancelled => "cancelled",
            };
            statement_row(
                &mut text,
                &format!("Remaining ({status}):"),
                &remaining_balance.to_string(),
            );
        }
        text.push_str(&subsection);
    }

    if ledger.payment_count > 0 {
        receipt_centered(&mut text, "PAYMENTS");
        for entry in &ledger.entries {
            let LedgerEntry::Payment {
                amount,
                method,
                occurred_at,
                reversed_at,
                ..
            } = entry
            else {
                continue;
            };
            statement_row(
                &mut text,
                &receipt_minute(*occurred_at, zone)?,
                &amount.to_string(),
            );
            let method = match method {
                Method::Cash => "Cash",
                Method::Card => "Card",
                Method::Other => "Other",
            };
            statement_row(&mut text, "Method:", method);
            if let Some(time) = reversed_at {
                statement_row(&mut text, "Reversed:", &receipt_minute(*time, zone)?);
            }
        }
        text.push_str(&subsection);
    }

    if ledger.return_count > 0 {
        receipt_centered(&mut text, "RETURNS");
        for entry in &ledger.entries {
            let LedgerEntry::Return {
                amount,
                occurred_at,
                order_number,
                is_cancel,
                ..
            } = entry
            else {
                continue;
            };
            // A return lowers what the customer owes, so it prints as a reduction.
            statement_row(
                &mut text,
                &format!("{} #{order_number}", receipt_minute(*occurred_at, zone)?),
                &format!("-{amount}"),
            );
            if *is_cancel {
                statement_lines(&mut text, "Cancelled sale");
            }
        }
        text.push_str(&subsection);
    }

    // The totals are worked out once, with the ledger, so this statement, the thermal statement
    // and the customer panel all print the same numbers.
    statement_row(&mut text, "Total Debts:", &ledger.total_debts);
    statement_row(&mut text, "Total Paid:", &ledger.total_paid);
    statement_row(&mut text, "Total Returned:", &ledger.total_returned);
    statement_row(&mut text, "Outstanding:", &ledger.total_remaining);
    text.push_str(&separator);
    receipt_typed_lines(&mut text, footer);
    Ok(text)
}

pub(crate) fn receipt_title(output: &mut String, shop: &str, header: &str) {
    receipt_centered(output, shop);
    if header.trim() != shop {
        receipt_typed_lines(output, header);
    }
}

/// A header or footer, centred: each line the owner typed on its own line, each wrapped to the
/// paper width when it is too long. The same lines as on the sales receipt.
pub(crate) fn receipt_typed_lines(output: &mut String, text: &str) {
    for line in typed_lines(text) {
        receipt_centered(output, line);
    }
}

pub(crate) fn receipt_minute(at: UtcMicros, zone: Tz) -> Result<String> {
    local_text(at, zone, "%Y-%m-%d %H:%M")
}

pub(crate) fn receipt_centered(output: &mut String, text: &str) {
    // The legacy width counts Unicode characters, including for unbroken words.
    let chars: Vec<_> = text
        .trim()
        .replace(['\t', '\n', '\r', '\x0b', '\x0c'], " ")
        .chars()
        .collect();
    let mut remaining = chars.as_slice();
    while !remaining.is_empty() {
        let mut end = remaining.len().min(RECEIPT_WIDTH);
        if end < remaining.len()
            && !remaining[end].is_whitespace()
            && let Some(space) = remaining[..end].iter().rposition(|c| c.is_whitespace())
        {
            end = space;
        }
        let line: String = remaining[..end].iter().collect();
        let line = line.trim_end();
        output.extend(std::iter::repeat_n(
            ' ',
            (RECEIPT_WIDTH - line.chars().count()) / 2,
        ));
        output.push_str(line);
        output.push('\n');
        remaining = &remaining[end..];
        while remaining.first().is_some_and(|c| c.is_whitespace()) {
            remaining = &remaining[1..];
        }
    }
}

pub(crate) fn receipt_row(output: &mut String, left: &str, right: &str) {
    output.push_str(left);
    let right_width = right.chars().count();
    let combined = left.chars().count() + right_width;
    let padding = if combined < RECEIPT_WIDTH {
        RECEIPT_WIDTH - combined
    } else {
        output.push('\n');
        RECEIPT_WIDTH.saturating_sub(right_width)
    };
    output.extend(std::iter::repeat_n(' ', padding));
    output.push_str(right);
    output.push('\n');
}

fn statement_row(output: &mut String, left: &str, right: &str) {
    if left.chars().count() <= RECEIPT_WIDTH
        && right.chars().count() <= RECEIPT_WIDTH
        && !left.contains(['\r', '\n'])
        && !right.contains(['\r', '\n'])
    {
        receipt_row(output, left, right);
    } else {
        statement_lines(output, left);
        statement_lines(output, right);
    }
}

fn statement_lines(output: &mut String, text: &str) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for mut line in normalized.split('\n') {
        while let Some((at, _)) = line.char_indices().nth(RECEIPT_WIDTH) {
            let (prefix, rest) = line.split_at(at);
            output.push_str(prefix);
            output.push('\n');
            line = rest;
        }
        output.push_str(line);
        output.push('\n');
    }
}
