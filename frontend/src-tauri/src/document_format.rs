//! Numbers and times the way a document prints them: "4,000.00", "-1,000.00" and
//! "23/11/2026 15:54". Pure; the shop's time zone comes from its settings.

use chrono_tz::Tz;

use crate::{
    error::Result,
    time::{UtcMicros, local_text},
};

/// A wire amount ("77500.50", "-1000.00") with the thousands grouped: "77,500.50".
/// The two decimals are kept as they are.
pub fn money_text(wire: &str) -> String {
    let (sign, unsigned) = wire
        .strip_prefix('-')
        .map_or(("", wire), |rest| ("-", rest));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "00"));
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}.{fraction}")
}

/// A stored UTC time as the shop's local "day/month/year hour:minute".
pub fn time_text(at: UtcMicros, zone: Tz) -> Result<String> {
    local_text(at, zone, "%d/%m/%Y %H:%M")
}
