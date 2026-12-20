//! The one rule that says which period, or which shift, a sale, a return and a cancel belong to. The
//! sales report and the summary above History both write their SQL from it, so for the same period
//! they count the same way. Every function returns text for a query where `?1` is the first
//! instant of the period and `?2` the end (either may be NULL).
//!
//! - A sale belongs to the period it was made in.
//! - A sale made AND cancelled inside the period is no sale of it (see [`voided`]): it is only counted
//!   as a cancelled order.
//! - A sale cancelled after the period was a sale of it.
//! - A return, or the cancel of a sale made before the period, belongs to the period it happened in
//!   (see [`kept_sale`]).
//!
//! A shift's report (see [`Span::Shift`]) follows the same rule with "the shift" in place of "the
//! period", but a row belongs to the shift it was linked to when it was saved, not to the shift
//! whose hours its time falls in.
#![cfg(windows)]

use crate::time;

/// `column` inside the period. With a bound it is the text every list uses (`time::range_sql`), so
/// SQLite searches the date index and reads only that range. With none (All time) the bound terms
/// are written the long way, because every row is read anyway and the scan of the table is faster
/// than a walk through the index (90 ms against 147 ms for the sold items of the speed shop).
/// `bounded` is false when the period has neither a start nor an end.
pub(crate) fn within(column: &str, bounded: bool) -> String {
    if bounded {
        time::range_sql(column)
    } else {
        format!("(?1 IS NULL OR {column} >= ?1) AND (?2 IS NULL OR {column} < ?2)")
    }
}

// When a sale was cancelled, as a SQL expression on the sale's table name or alias (NULL for a sale
// that was not cancelled). A new cancel has a record with its time. An old cancelled sale has none,
// and it is taken as cancelled when it was made.
fn cancelled_at(sale: &str) -> String {
    format!(
        "CASE WHEN {sale}.is_cancelled=1 THEN COALESCE(
             (SELECT x.occurred_at FROM sale_returns x WHERE x.sale_id={sale}.id AND x.is_cancel=1),
             {sale}.occurred_at) END"
    )
}

/// The sale was made and cancelled inside the period: for that period it is not a sale. Every query
/// that reads sales, what was paid on them or what came back from them leaves such a sale out, and
/// only the sale totals count it, as a cancelled order. A sale cancelled after the period was a sale
/// of it, and one cancelled in the period but made before it is not voided: its cancel is a return
/// of the period, as a part taken back would be. `sale` is the sale's table name or alias.
pub(crate) fn voided(sale: &str, bounded: bool) -> String {
    format!(
        "({sale}.is_cancelled=1 AND {} AND {})",
        within(&format!("{sale}.occurred_at"), bounded),
        within(&cancelled_at(sale), bounded)
    )
}

/// The sale a return was made on was not voided in the period, so the return counts in it.
/// `sale_id` is the return's column.
pub(crate) fn kept_sale(sale_id: &str, bounded: bool) -> String {
    format!(
        "NOT EXISTS(SELECT 1 FROM sales k WHERE k.id={sale_id} AND {})",
        voided("k", bounded)
    )
}

/// What a report is limited to: a period of time, or one shift of the drawer.
#[derive(Clone, Copy)]
pub(crate) enum Span {
    /// The rows saved in a period of time. `bounded` is false when it has neither a start nor an
    /// end (All time). `?1` and `?2` are its first instant and its end.
    Period { bounded: bool },
    /// The rows saved while one shift was open: the ones linked to it (`sales.shift_id` and the
    /// like). The PC clock does not matter. `?1` is the shift's id and `?2` is not used.
    Shift,
}

impl Span {
    /// The row belongs to the span. `time` is its date column and `shift` the column that links it
    /// to the shift it was saved in.
    pub(crate) fn within(self, time: &str, shift: &str) -> String {
        match self {
            Span::Period { bounded } => within(time, bounded),
            Span::Shift => format!("{shift}=?1"),
        }
    }

    /// The sale was made and cancelled inside the span (see [`voided`]). A sale cancelled in a
    /// later shift, or with no shift open, is a sale of its own shift. An old cancelled sale has no
    /// cancel record and is taken as cancelled in the shift it was made in. `sale` is the sale's
    /// table name or alias.
    pub(crate) fn voided(self, sale: &str) -> String {
        match self {
            Span::Period { bounded } => voided(sale, bounded),
            Span::Shift => format!(
                "({sale}.is_cancelled=1 AND {sale}.shift_id=?1 AND NOT EXISTS(
                     SELECT 1 FROM sale_returns x
                     WHERE x.sale_id={sale}.id AND x.is_cancel=1 AND x.shift_id IS NOT ?1))"
            ),
        }
    }

    /// The sale a return was made on was not voided in the span (see [`kept_sale`]). `sale_id` is
    /// the return's column.
    pub(crate) fn kept_sale(self, sale_id: &str) -> String {
        match self {
            Span::Period { bounded } => kept_sale(sale_id, bounded),
            Span::Shift => format!(
                "NOT EXISTS(SELECT 1 FROM sales k WHERE k.id={sale_id} AND {})",
                self.voided("k")
            ),
        }
    }

    /// The payment was not reversed inside the span: one made in the span counts there unless it was
    /// reversed in that same span. `payment` is the debt payment's table name or alias.
    pub(crate) fn not_undone(self, payment: &str) -> String {
        match self {
            Span::Period { bounded } => {
                let column = format!("{payment}.reversed_at");
                format!(
                    "NOT ({column} IS NOT NULL AND {})",
                    within(&column, bounded)
                )
            }
            Span::Shift => format!("{payment}.reversed_shift_id IS NOT ?1"),
        }
    }

    /// The payment was made outside the span, before it or in another shift (one made with no shift
    /// open is in none), and reversed inside it: its money is taken back in the span. `payment` is
    /// the debt payment's table name or alias.
    pub(crate) fn taken_back(self, payment: &str) -> String {
        match self {
            Span::Period { bounded } => format!(
                "(?1 IS NOT NULL AND {payment}.occurred_at < ?1)
                   AND {payment}.reversed_at IS NOT NULL AND {}",
                within(&format!("{payment}.reversed_at"), bounded)
            ),
            Span::Shift => format!(
                "{payment}.reversed_shift_id=?1 AND {payment}.shift_id IS NOT ?1"
            ),
        }
    }
}
