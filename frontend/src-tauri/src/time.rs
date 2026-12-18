use crate::error::{ApiError, Result};
use chrono::{
    DateTime, Datelike, Days, Duration, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc,
};
use chrono_tz::{GapInfo, Tz};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMicros(i64);

/// The zone a shop uses until the owner picks another one.
pub const DEFAULT_ZONE_NAME: &str = "Asia/Damascus";

/// The shop's time zone and the time its business day ends (minutes after midnight, 0 to 360).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopClock {
    pub zone: Tz,
    pub day_end_minutes: u32,
}

impl Default for ShopClock {
    fn default() -> Self {
        Self {
            zone: chrono_tz::Asia::Damascus,
            day_end_minutes: 0,
        }
    }
}

/// An IANA zone name the app knows, such as "Asia/Damascus".
pub fn parse_zone(name: &str) -> Option<Tz> {
    name.parse::<Tz>().ok()
}

/// "HH:MM" from "00:00" to "06:00", as minutes after midnight.
pub fn parse_day_end(value: &str) -> Option<u32> {
    let bytes = value.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return None;
    }
    let digits = |pair: &[u8]| -> Option<u32> {
        pair.iter().try_fold(0u32, |total, b| {
            b.is_ascii_digit().then(|| total * 10 + u32::from(b - b'0'))
        })
    };
    let (hours, minutes) = (digits(&bytes[..2])?, digits(&bytes[3..])?);
    let total = hours * 60 + minutes;
    (minutes < 60 && total <= 6 * 60).then_some(total)
}

/// A stored time as shop-local text, e.g. "%d/%m/%Y %H:%M".
pub fn local_text(at: UtcMicros, zone: Tz, format: &str) -> Result<String> {
    Ok(at.datetime()?.with_timezone(&zone).format(format).to_string())
}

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

fn local(instant: NaiveDateTime, zone: Tz) -> Result<i64> {
    // Neither side of a DST fold/gap is silently selected.
    let date = zone
        .from_local_datetime(&instant)
        .single()
        .ok_or_else(invalid)?;
    UtcMicros::from_datetime(date).map(UtcMicros::value)
}

fn start_of_day(day: NaiveDate, minutes: u32, zone: Tz) -> Result<i64> {
    let start = day
        .and_hms_opt(0, 0, 0)
        .ok_or_else(invalid)?
        .checked_add_signed(Duration::minutes(i64::from(minutes)))
        .ok_or_else(invalid)?;
    // Ranges begin at the first instant of the day, including after a gap.
    let first = zone
        .from_local_datetime(&start)
        .earliest()
        .or_else(|| GapInfo::new(&start, &zone)?.end)
        .ok_or_else(invalid)?;
    UtcMicros::from_datetime(first).map(UtcMicros::value)
}

fn parse_bound(value: &str, upper: bool, zone: Tz) -> Result<i64> {
    if value.len() == 10 {
        if !date_shape(value.as_bytes()) {
            return Err(invalid());
        }
        let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| invalid())?;
        return start_of_day(
            if upper {
                day.succ_opt().ok_or_else(invalid)?
            } else {
                day
            },
            0,
            zone,
        );
    }
    validate_timestamp(value)?;
    let micros = if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        UtcMicros::from_datetime(date)?.value()
    } else {
        let date = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
            .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f"))
            .map_err(|_| invalid())?;
        local(date, zone)?
    };
    if upper {
        micros.checked_add(1).ok_or_else(invalid)
    } else {
        Ok(micros)
    }
}

/// Period bounds in the shop zone. The presets begin at the shop's day end; custom dates are
/// calendar days.
pub fn resolve(period: &Period, now: UtcMicros, clock: ShopClock) -> Result<DateBounds> {
    let zone = clock.zone;
    let day_end = clock.day_end_minutes;
    let explicit = period.from_date.is_some() || period.to_date.is_some();
    if explicit && period.preset.is_some_and(|p| p != Preset::AllTime) {
        return Err(ApiError::validation(
            "period",
            "Use a preset or explicit bounds.",
        ));
    }
    let (from, to, label) = match period.preset {
        Some(Preset::Today | Preset::ThisWeek | Preset::ThisMonth) => {
            let today = now
                .datetime()?
                .with_timezone(&zone)
                .naive_local()
                .checked_sub_signed(Duration::minutes(i64::from(day_end)))
                .ok_or_else(invalid)?
                .date();
            let first = match period.preset {
                Some(Preset::ThisWeek) => today
                    .checked_sub_days(Days::new(u64::from(today.weekday().num_days_from_monday())))
                    .ok_or_else(invalid)?,
                Some(Preset::ThisMonth) => today.with_day(1).ok_or_else(invalid)?,
                _ => today,
            };
            (
                Some(start_of_day(first, day_end, zone)?),
                Some(start_of_day(
                    today.succ_opt().ok_or_else(invalid)?,
                    day_end,
                    zone,
                )?),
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
                .map(|v| parse_bound(v, false, zone))
                .transpose()?,
            period
                .to_date
                .as_deref()
                .map(|v| parse_bound(v, true, zone))
                .transpose()?,
            if explicit { "custom" } else { "allTime" },
        ),
    };
    bounds(from, to, label)
}

/// The SQL that keeps `column` inside a period: `?1` is its first instant (inclusive) and `?2` the
/// end (exclusive), and a NULL leaves that side open. Every list and report that reads a period
/// asks it this way. It is written with `COALESCE`, not as `(?1 IS NULL OR column >= ?1)`, because
/// only this form lets SQLite search an index on `column` for just the range. The other form reads
/// the whole table.
pub fn range_sql(column: &str) -> String {
    format!(
        "{column} >= COALESCE(?1, {}) AND {column} < COALESCE(?2, {})",
        i64::MIN + 1,
        i64::MAX
    )
}

/// Bounds from raw microseconds: `from` inclusive, `to` exclusive.
pub fn bounds(from: Option<i64>, to: Option<i64>, label: &str) -> Result<DateBounds> {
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
