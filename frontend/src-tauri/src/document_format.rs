//! Numbers and times the way a document prints them: "4,000.00", "-1,000.00" and
//! "23/11/2026 15:54". Pure; the PC's clock offset always comes from the caller.

use chrono::Duration;

use crate::{
    error::{ApiError, Result},
    time::UtcMicros,
};

/// No time zone is more than 14 hours away from UTC, in either direction.
const MAX_OFFSET_MINUTES: i32 = 14 * 60;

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

/// The caller's `utc_offset_minutes` (minutes east of UTC) must be a real time zone.
pub fn check_offset(utc_offset_minutes: i32) -> Result<()> {
    if (-MAX_OFFSET_MINUTES..=MAX_OFFSET_MINUTES).contains(&utc_offset_minutes) {
        Ok(())
    } else {
        Err(ApiError::validation(
            "utc_offset_minutes",
            "The time zone offset is out of range.",
        ))
    }
}

/// A stored UTC time as the shop's local "day/month/year hour:minute".
pub fn time_text(at: UtcMicros, utc_offset_minutes: i32) -> Result<String> {
    check_offset(utc_offset_minutes)?;
    let local = at
        .datetime()?
        .checked_add_signed(Duration::minutes(i64::from(utc_offset_minutes)))
        .ok_or_else(|| ApiError::validation("utc_offset_minutes", "The time is out of range."))?;
    Ok(local.format("%d/%m/%Y %H:%M").to_string())
}
