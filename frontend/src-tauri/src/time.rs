use crate::error::{ApiError, Result};
use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::{Asia::Damascus, GapInfo};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMicros(i64);

thread_local! {
    static TEST_NOW: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// The clock seam for tests: `UtcMicros::now()` on this thread returns `at` until it is
/// set again; `None` gives the real clock back. The app never calls this.
#[doc(hidden)]
pub fn set_test_now(at: Option<UtcMicros>) {
    TEST_NOW.set(at.map(UtcMicros::value));
}

impl UtcMicros {
    pub fn new(value: i64) -> Result<Self> {
        let date = DateTime::<Utc>::from_timestamp_micros(value).ok_or_else(invalid)?;
        // RFC3339 has four-digit years; Chrono also supports extended years.
        if !(0..=9999).contains(&date.year()) {
            return Err(invalid());
        }
        Ok(Self(value))
    }
    pub fn now() -> Self {
        Self(
            TEST_NOW
                .get()
                .unwrap_or_else(|| Utc::now().timestamp_micros()),
        )
    }
    pub fn value(self) -> i64 {
        self.0
    }
    pub fn datetime(self) -> Result<DateTime<Utc>> {
        DateTime::from_timestamp_micros(self.0).ok_or_else(invalid)
    }
    pub fn wire(self) -> Result<String> {
        Ok(self
            .datetime()?
            .to_rfc3339_opts(SecondsFormat::Micros, true))
    }
    pub fn parse(value: &str) -> Result<Self> {
        validate_timestamp(value)?;
        let parsed = DateTime::parse_from_rfc3339(value).map_err(|_| invalid())?;
        Self::from_datetime(parsed)
    }

    fn from_datetime<Tz: TimeZone>(date: DateTime<Tz>) -> Result<Self> {
        let nanos = date.timestamp_subsec_nanos();
        // Leap seconds and submicrosecond values have no exact UTC-microsecond value.
        if nanos >= 1_000_000_000 || nanos % 1000 != 0 {
            return Err(invalid());
        }
        Self::new(date.timestamp_micros())
    }
}

impl Serialize for UtcMicros {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.wire().map_err(serde::ser::Error::custom)?)
    }
}
impl<'de> Deserialize<'de> for UtcMicros {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
pub enum Preset {
    #[serde(rename = "today")]
    Today,
    #[serde(rename = "this_week")]
    ThisWeek,
    #[serde(rename = "this_month")]
    ThisMonth,
    #[serde(rename = "allTime")]
    AllTime,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    #[serde(default, deserialize_with = "present")]
    pub preset: Option<Preset>,
    #[serde(default, deserialize_with = "present")]
    pub from_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub to_date: Option<String>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Serialize)]
pub struct DateBounds {
    pub from_inclusive: Option<i64>,
    pub to_exclusive: Option<i64>,
    pub from_date: String,
    pub to_date: String,
    pub period_label: String,
}

fn invalid() -> ApiError {
    ApiError::validation("period", "Invalid, ambiguous or out-of-range date.")
}

fn date_shape(value: &[u8]) -> bool {
    value.len() == 10
        && value.iter().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

fn validate_timestamp(value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if bytes.len() < 19
        || !date_shape(&bytes[..10])
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || !bytes[11..19].iter().enumerate().all(|(i, b)| {
            if matches!(i, 2 | 5) {
                *b == b':'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return Err(invalid());
    }
    if bytes.get(19) == Some(&b'.') {
        // Chrono discards digits beyond nanoseconds; inspect the original precision.
        let digits = bytes[20..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 || bytes[20..20 + digits].iter().skip(6).any(|b| *b != b'0') {
            return Err(invalid());
        }
    }
    Ok(())
}

fn local(instant: NaiveDateTime) -> Result<i64> {
    // Neither side of a DST fold/gap is silently selected.
    let date = Damascus
        .from_local_datetime(&instant)
        .single()
        .ok_or_else(invalid)?;
    UtcMicros::from_datetime(date).map(UtcMicros::value)
}

fn start_of_day(day: NaiveDate) -> Result<i64> {
    let midnight = day.and_hms_opt(0, 0, 0).ok_or_else(invalid)?;
    // Calendar ranges begin at the first instant of the day, including after a midnight gap.
    let first = Damascus
        .from_local_datetime(&midnight)
        .earliest()
        .or_else(|| GapInfo::new(&midnight, &Damascus)?.end)
        .ok_or_else(invalid)?;
    UtcMicros::from_datetime(first).map(UtcMicros::value)
}

fn parse_bound(value: &str, upper: bool) -> Result<i64> {
    if value.len() == 10 {
        if !date_shape(value.as_bytes()) {
            return Err(invalid());
        }
        let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| invalid())?;
        return start_of_day(if upper {
            day.succ_opt().ok_or_else(invalid)?
        } else {
            day
        });
    }
    validate_timestamp(value)?;
    let micros = if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        UtcMicros::from_datetime(date)?.value()
    } else {
        let date = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
            .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f"))
            .map_err(|_| invalid())?;
        local(date)?
    };
    if upper {
        micros.checked_add(1).ok_or_else(invalid)
    } else {
        Ok(micros)
    }
}

pub fn resolve(period: &Period, now: UtcMicros) -> Result<DateBounds> {
    let explicit = period.from_date.is_some() || period.to_date.is_some();
    if explicit && period.preset.is_some_and(|p| p != Preset::AllTime) {
        return Err(ApiError::validation(
            "period",
            "Use a preset or explicit bounds.",
        ));
    }
    let (from, to, label) = match period.preset {
        Some(Preset::Today | Preset::ThisWeek | Preset::ThisMonth) => {
            let today = now.datetime()?.with_timezone(&Damascus).date_naive();
            let first = match period.preset {
                Some(Preset::ThisWeek) => today
                    .checked_sub_days(Days::new(u64::from(today.weekday().num_days_from_monday())))
                    .ok_or_else(invalid)?,
                Some(Preset::ThisMonth) => today.with_day(1).ok_or_else(invalid)?,
                _ => today,
            };
            (
                Some(start_of_day(first)?),
                Some(start_of_day(today.succ_opt().ok_or_else(invalid)?)?),
                match period.preset {
                    Some(Preset::ThisWeek) => "this_week",
                    Some(Preset::ThisMonth) => "this_month",
                    _ => "today",
                },
            )
        }
        _ => (
            period
                .from_date
                .as_deref()
                .map(|v| parse_bound(v, false))
                .transpose()?,
            period
                .to_date
                .as_deref()
                .map(|v| parse_bound(v, true))
                .transpose()?,
            if explicit { "custom" } else { "allTime" },
        ),
    };
    if matches!((from,to), (Some(a),Some(b)) if a >= b) {
        return Err(invalid());
    }
    Ok(DateBounds {
        from_inclusive: from,
        to_exclusive: to,
        from_date: from
            .map(|v| UtcMicros::new(v).and_then(UtcMicros::wire))
            .transpose()?
            .unwrap_or_default(),
        to_date: to
            .map(|v| {
                v.checked_sub(1)
                    .ok_or_else(invalid)
                    .and_then(UtcMicros::new)
                    .and_then(UtcMicros::wire)
            })
            .transpose()?
            .unwrap_or_default(),
        period_label: label.into(),
    })
}
