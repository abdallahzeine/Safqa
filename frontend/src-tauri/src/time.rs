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

/// One end of a custom range. A date ("2026-12-18") is a business day of the shop, so it runs from
/// the day end on that date up to the day end on the next one, the same as a preset. A time
/// ("2026-12-18T01:30:00") is exactly that instant, whatever the day end.
fn parse_bound(value: &str, upper: bool, clock: ShopClock) -> Result<i64> {
    let zone = clock.zone;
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
            clock.day_end_minutes,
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

/// The shop's business day at `at`. It begins at the day end, so with a day end of 04:00 the hour
/// 02:30 still belongs to the day before.
pub fn shop_day(at: UtcMicros, clock: ShopClock) -> Result<NaiveDate> {
    Ok(at
        .datetime()?
        .with_timezone(&clock.zone)
        .naive_local()
        .checked_sub_signed(Duration::minutes(i64::from(clock.day_end_minutes)))
        .ok_or_else(invalid)?
        .date())
}

/// Period bounds in the shop zone. Every day is a business day that begins at the shop's day end:
/// the presets and custom dates alike. A custom range from date A to date B runs from the day end
/// on A up to the day end on the day after B, so it covers exactly what the same days cover as a
/// preset. A bound with a time in it is that exact instant.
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
            let today = shop_day(now, clock)?;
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
                .map(|v| parse_bound(v, false, clock))
                .transpose()?,
            period
                .to_date
                .as_deref()
                .map(|v| parse_bound(v, true, clock))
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

#[cfg(test)]
mod tests {
    use super::*;

    const DAMASCUS: Tz = chrono_tz::Asia::Damascus;
    const BERLIN: Tz = chrono_tz::Europe::Berlin;

    fn clock(zone: Tz, day_end: &str) -> ShopClock {
        ShopClock {
            zone,
            day_end_minutes: parse_day_end(day_end).expect("day end"),
        }
    }

    /// The shop-local wall-clock time "YYYY-MM-DD HH:MM" as stored microseconds.
    fn at(zone: Tz, text: &str) -> i64 {
        let time = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("test time");
        local(time, zone).expect("test time exists in the zone")
    }

    fn custom(from: Option<&str>, to: Option<&str>) -> Period {
        Period {
            preset: None,
            from_date: from.map(str::to_owned),
            to_date: to.map(str::to_owned),
        }
    }

    fn resolve_custom(clock: ShopClock, from: Option<&str>, to: Option<&str>) -> DateBounds {
        // Custom dates ignore "now"; any instant will do.
        let now = UtcMicros::new(at(clock.zone, "2026-12-19 12:00")).expect("now");
        resolve(&custom(from, to), now, clock).expect("custom period")
    }

    fn preset(clock: ShopClock, preset: Preset, now: &str) -> DateBounds {
        let period = Period {
            preset: Some(preset),
            ..Period::default()
        };
        let now = UtcMicros::new(at(clock.zone, now)).expect("now");
        resolve(&period, now, clock).expect("preset period")
    }

    fn holds(bounds: &DateBounds, instant: i64) -> bool {
        bounds.from_inclusive.is_none_or(|from| instant >= from)
            && bounds.to_exclusive.is_none_or(|to| instant < to)
    }

    fn same_span(custom: &DateBounds, preset: &DateBounds) {
        assert_eq!(custom.from_inclusive, preset.from_inclusive);
        assert_eq!(custom.to_exclusive, preset.to_exclusive);
        assert_eq!(custom.from_date, preset.from_date);
        assert_eq!(custom.to_date, preset.to_date);
    }

    #[test]
    fn the_shop_day_begins_at_the_day_end() {
        for (end, instant, day) in [
            // 02:30 on the 23rd in Damascus (UTC+3).
            ("04:00", "2026-12-22T23:30:00.000000Z", "2026-12-22"),
            // 04:00 on the 23rd.
            ("04:00", "2026-12-23T01:00:00.000000Z", "2026-12-23"),
            ("00:00", "2026-12-22T21:00:00.000000Z", "2026-12-23"),
        ] {
            let at = UtcMicros::parse(instant).expect("test instant");
            let found = shop_day(at, clock(DAMASCUS, end)).expect("shop day");
            assert_eq!(found.to_string(), day, "{end} {instant}");
        }
    }

    #[test]
    fn a_custom_date_is_a_business_day_that_ends_at_the_day_end() {
        let shop = clock(DAMASCUS, "04:00");
        let day = resolve_custom(shop, Some("2026-12-18"), Some("2026-12-18"));

        // 18 December runs from 04:00 on the 18th up to 04:00 on the 19th.
        assert!(holds(&day, at(DAMASCUS, "2026-12-18 04:00")));
        assert!(holds(&day, at(DAMASCUS, "2026-12-19 01:30")));
        assert!(!holds(&day, at(DAMASCUS, "2026-12-18 01:30")));
        assert!(!holds(&day, at(DAMASCUS, "2026-12-19 04:00")));
        // To the microsecond.
        assert!(holds(&day, at(DAMASCUS, "2026-12-19 04:00") - 1));
        assert!(!holds(&day, at(DAMASCUS, "2026-12-18 04:00") - 1));
        assert_eq!(day.period_label, "custom");
        // Damascus is UTC+3: 04:00 local is 01:00 UTC.
        assert_eq!(day.from_date, "2026-12-18T01:00:00.000000Z");
        assert_eq!(day.to_date, "2026-12-19T00:59:59.999999Z");
    }

    #[test]
    fn a_range_of_custom_dates_runs_from_the_first_day_start_to_the_last_day_end() {
        let shop = clock(DAMASCUS, "04:00");
        let range = resolve_custom(shop, Some("2026-12-16"), Some("2026-12-18"));
        assert_eq!(range.from_inclusive, Some(at(DAMASCUS, "2026-12-16 04:00")));
        assert_eq!(range.to_exclusive, Some(at(DAMASCUS, "2026-12-19 04:00")));
    }

    #[test]
    fn with_a_day_end_of_midnight_custom_dates_are_calendar_days_as_before() {
        let shop = clock(DAMASCUS, "00:00");
        let day = resolve_custom(shop, Some("2026-12-18"), Some("2026-12-18"));
        assert_eq!(day.from_inclusive, Some(at(DAMASCUS, "2026-12-18 00:00")));
        assert_eq!(day.to_exclusive, Some(at(DAMASCUS, "2026-12-19 00:00")));
        assert_eq!(day.from_date, "2026-12-17T21:00:00.000000Z");
        assert_eq!(day.to_date, "2026-12-18T20:59:59.999999Z");
        assert!(holds(&day, at(DAMASCUS, "2026-12-18 00:00")));
        assert!(holds(&day, at(DAMASCUS, "2026-12-18 23:59")));
        assert!(!holds(&day, at(DAMASCUS, "2026-12-19 00:00")));
        // The default shop clock has a day end of midnight.
        let default = resolve_custom(ShopClock::default(), Some("2026-12-18"), Some("2026-12-18"));
        same_span(&default, &day);
    }

    #[test]
    fn custom_dates_cover_exactly_what_the_matching_preset_covers() {
        let shop = clock(DAMASCUS, "04:00");
        // 01:30 on Saturday 19 December: the business day is still Friday the 18th.
        let now = "2026-12-19 01:30";
        same_span(
            &resolve_custom(shop, Some("2026-12-18"), Some("2026-12-18")),
            &preset(shop, Preset::Today, now),
        );
        same_span(
            &resolve_custom(shop, Some("2026-12-14"), Some("2026-12-18")),
            &preset(shop, Preset::ThisWeek, now),
        );
        same_span(
            &resolve_custom(shop, Some("2026-12-01"), Some("2026-12-18")),
            &preset(shop, Preset::ThisMonth, now),
        );
        // Once 04:00 has passed it is the 19th.
        same_span(
            &resolve_custom(shop, Some("2026-12-19"), Some("2026-12-19")),
            &preset(shop, Preset::Today, "2026-12-19 04:00"),
        );
    }

    #[test]
    fn a_from_only_and_a_to_only_date_each_use_the_day_end() {
        let shop = clock(DAMASCUS, "04:00");
        let from_only = resolve_custom(shop, Some("2026-12-18"), None);
        assert_eq!(from_only.from_inclusive, Some(at(DAMASCUS, "2026-12-18 04:00")));
        assert_eq!(from_only.to_exclusive, None);
        assert_eq!(from_only.to_date, "");
        assert_eq!(from_only.period_label, "custom");

        let to_only = resolve_custom(shop, None, Some("2026-12-18"));
        assert_eq!(to_only.from_inclusive, None);
        assert_eq!(to_only.to_exclusive, Some(at(DAMASCUS, "2026-12-19 04:00")));
        assert_eq!(to_only.from_date, "");
        assert_eq!(to_only.period_label, "custom");
    }

    #[test]
    fn a_bound_with_a_time_in_it_does_not_use_the_day_end() {
        let shop = clock(DAMASCUS, "04:00");
        // Shop-local times without an offset.
        let local_times = resolve_custom(
            shop,
            Some("2026-12-18T01:30:00"),
            Some("2026-12-19 01:30:00.250000"),
        );
        assert_eq!(local_times.from_inclusive, Some(at(DAMASCUS, "2026-12-18 01:30")));
        // The upper bound is the instant itself, made exclusive by one microsecond.
        assert_eq!(
            local_times.to_exclusive,
            Some(at(DAMASCUS, "2026-12-19 01:30") + 250_001)
        );
        // Instants with an offset.
        let instants = resolve_custom(
            shop,
            Some("2026-12-18T01:30:00Z"),
            Some("2026-12-19T10:00:00+02:00"),
        );
        assert_eq!(
            instants.from_inclusive,
            Some(UtcMicros::parse("2026-12-18T01:30:00Z").unwrap().value())
        );
        assert_eq!(
            instants.to_exclusive,
            Some(UtcMicros::parse("2026-12-19T08:00:00Z").unwrap().value() + 1)
        );
        // A date on one side and a time on the other: only the date takes the day end.
        let mixed = resolve_custom(shop, Some("2026-12-18"), Some("2026-12-19T01:30:00"));
        assert_eq!(mixed.from_inclusive, Some(at(DAMASCUS, "2026-12-18 04:00")));
        assert_eq!(mixed.to_exclusive, Some(at(DAMASCUS, "2026-12-19 01:30") + 1));
    }

    #[test]
    fn a_bad_date_or_a_reversed_range_is_still_refused() {
        let shop = clock(DAMASCUS, "04:00");
        let now = UtcMicros::new(at(DAMASCUS, "2026-12-19 12:00")).unwrap();
        for (from, to) in [
            (Some("2026-12-19"), Some("2026-12-18")),
            (Some("2026-02-30"), None),
            (None, Some("18/12/2026")),
            (Some("2026-12-1"), None),
        ] {
            assert!(resolve(&custom(from, to), now, shop).is_err(), "{from:?} {to:?}");
        }
        // A one-day range is never empty, whatever the day end.
        for end in ["00:00", "03:00", "06:00"] {
            let day = resolve_custom(clock(DAMASCUS, end), Some("2026-12-18"), Some("2026-12-18"));
            assert!(day.from_inclusive < day.to_exclusive, "{end}");
        }
    }

    #[test]
    fn custom_days_stay_valid_ordered_and_back_to_back_across_daylight_saving_changes() {
        // Berlin moves its clocks at 02:00 on 29 March 2026 (an hour is skipped) and at 03:00 on
        // 25 October 2026 (an hour happens twice). Day ends of 02:00 and 02:30 fall inside both.
        for end in ["00:00", "01:00", "02:00", "02:30", "03:00", "04:00", "06:00"] {
            let shop = clock(BERLIN, end);
            for (first, last) in [("2026-03-26", "2026-04-01"), ("2026-10-22", "2026-10-28")] {
                let mut day = NaiveDate::parse_from_str(first, "%Y-%m-%d").unwrap();
                let last = NaiveDate::parse_from_str(last, "%Y-%m-%d").unwrap();
                let mut previous_end = None;
                while day <= last {
                    let text = day.format("%Y-%m-%d").to_string();
                    let found = resolve_custom(shop, Some(&text), Some(&text));
                    let (from, to) = (found.from_inclusive.unwrap(), found.to_exclusive.unwrap());
                    let hours = (to - from) / 3_600_000_000;
                    assert!(from < to && (22..=26).contains(&hours), "{end} {text}: {hours}h");
                    // Each day starts the instant the one before it ended.
                    if let Some(previous) = previous_end {
                        assert_eq!(from, previous, "{end} {text}");
                    }
                    previous_end = Some(to);
                    day = day.succ_opt().unwrap();
                }
            }
        }
    }

    #[test]
    fn a_day_end_inside_a_daylight_saving_change_gives_the_expected_instants() {
        // 04:00 is after the change on the day itself: 28 March is 23 hours long.
        let shop = clock(BERLIN, "04:00");
        let before = resolve_custom(shop, Some("2026-03-28"), Some("2026-03-28"));
        assert_eq!(before.from_date, "2026-03-28T03:00:00.000000Z"); // 04:00 CET
        assert_eq!(before.to_date, "2026-03-29T01:59:59.999999Z"); // 04:00 CEST is 02:00 UTC
        let change = resolve_custom(shop, Some("2026-03-29"), Some("2026-03-29"));
        assert_eq!(change.from_date, "2026-03-29T02:00:00.000000Z");
        assert_eq!(change.to_date, "2026-03-30T01:59:59.999999Z");

        // 02:30 does not exist on 29 March: that day starts when the clock reaches 03:00.
        let shop = clock(BERLIN, "02:30");
        let skipped = resolve_custom(shop, Some("2026-03-29"), Some("2026-03-29"));
        assert_eq!(skipped.from_date, "2026-03-29T01:00:00.000000Z"); // 03:00 CEST
        assert_eq!(skipped.to_date, "2026-03-30T00:29:59.999999Z"); // 02:30 CEST
        // 02:30 happens twice on 25 October: the day starts at the first one (00:30 UTC).
        let repeated = resolve_custom(shop, Some("2026-10-25"), Some("2026-10-25"));
        assert_eq!(repeated.from_date, "2026-10-25T00:30:00.000000Z");
        assert_eq!(repeated.to_date, "2026-10-26T01:29:59.999999Z"); // 02:30 CET
    }
}
