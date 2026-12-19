//! The one rule that says which period a sale, a return and a cancel belong to. The sales report and
//! the summary above History both write their SQL from it, so for the same period they count the same
//! way. Every function returns text for a query where `?1` is the first instant of the period and `?2`
//! the end (either may be NULL).
//!
//! - A sale belongs to the period it was made in.
//! - A sale made AND cancelled inside the period is no sale of it (see [`voided`]): it is only counted
//!   as a cancelled order.
//! - A sale cancelled after the period was a sale of it.
//! - A return, or the cancel of a sale made before the period, belongs to the period it happened in
//!   (see [`kept_sale`]).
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
