use crate::error::{ApiError, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, str::FromStr};

pub const MAX_CENTS: i64 = 999_999_999_999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money(i64);

impl Money {
    pub const ZERO: Self = Self(0);

    pub fn from_cents(cents: i64) -> Result<Self> {
        if (0..=MAX_CENTS).contains(&cents) {
            Ok(Self(cents))
        } else {
            Err(ApiError::validation("amount", "Amount is out of range."))
        }
    }

    pub fn cents(self) -> i64 {
        self.0
    }

    pub fn positive(self) -> Result<Self> {
        if self.0 > 0 {
            Ok(self)
        } else {
            Err(ApiError::validation("amount", "Amount must be positive."))
        }
    }

    pub fn checked_add(self, other: Self) -> Result<Self> {
        Self::from_cents(self.0.checked_add(other.0).ok_or_else(overflow)?)
    }

    pub fn checked_mul(self, quantity: u32) -> Result<Self> {
        if !(1..=100_000).contains(&quantity) {
            return Err(ApiError::validation(
                "quantity",
                "Quantity must be between 1 and 100000.",
            ));
        }
        Self::from_cents(
            self.0
                .checked_mul(i64::from(quantity))
                .ok_or_else(overflow)?,
        )
    }
}

fn overflow() -> ApiError {
    ApiError::validation("amount", "Amount is out of range.")
}

impl FromStr for Money {
    type Err = ApiError;
    fn from_str(value: &str) -> Result<Self> {
        let (whole, fraction) = value
            .split_once('.')
            .map_or((value, None), |(a, b)| (a, Some(b)));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || fraction.is_some_and(|v| {
                v.is_empty() || v.len() > 2 || !v.bytes().all(|b| b.is_ascii_digit())
            })
        {
            return Err(ApiError::validation(
                "amount",
                "Use digits and at most two decimal places.",
            ));
        }
        let units = whole.bytes().try_fold(0i64, |sum, b| {
            sum.checked_mul(10)
                .and_then(|v| v.checked_add(i64::from(b - b'0')))
                .ok_or_else(overflow)
        })?;
        let fractional = match fraction {
            None => 0,
            Some(v) if v.len() == 1 => i64::from(v.as_bytes()[0] - b'0') * 10,
            Some(v) => i64::from(v.as_bytes()[0] - b'0') * 10 + i64::from(v.as_bytes()[1] - b'0'),
        };
        Self::from_cents(
            units
                .checked_mul(100)
                .and_then(|v| v.checked_add(fractional))
                .ok_or_else(overflow)?,
        )
    }
}

pub fn format_cents(cents: i128) -> String {
    let magnitude = cents.unsigned_abs();
    format!(
        "{}{}.{:02}",
        if cents < 0 { "-" } else { "" },
        magnitude / 100,
        magnitude % 100
    )
}

pub fn checked_sum(values: impl IntoIterator<Item = i64>) -> Result<i128> {
    values.into_iter().try_fold(0i128, |sum, v| {
        sum.checked_add(i128::from(v)).ok_or_else(overflow)
    })
}

pub fn average_cents(total: i128, count: u64) -> Result<i128> {
    if count == 0 {
        return Ok(0);
    }
    let divisor = i128::from(count);
    let quotient = total / divisor;
    let remainder = total % divisor;
    let twice = remainder
        .unsigned_abs()
        .checked_mul(2)
        .ok_or_else(overflow)?;
    if twice > divisor as u128 || (twice == divisor as u128 && quotient % 2 != 0) {
        quotient.checked_add(total.signum()).ok_or_else(overflow)
    } else {
        Ok(quotient)
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_cents(i128::from(self.0)))
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}
