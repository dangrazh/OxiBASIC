use std::time::{SystemTime, UNIX_EPOCH};

use crate::vm::{VmError, VmResult};

const OLE_AUTOMATION_UNIX_EPOCH_DAYS: f64 = 25_569.0;
const SECONDS_PER_DAY: f64 = 86_400.0;
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatePart {
    Year,
    Quarter,
    Month,
    DayOfYear,
    Day,
    Weekday,
    WeekOfYear,
    Hour,
    Minute,
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTimeFormat {
    GeneralDate,
    LongDate,
    ShortDate,
    LongTime,
    ShortTime,
}

pub fn current_date_serial() -> VmResult<f64> {
    Ok(current_serial()?.floor())
}

pub fn current_time_serial() -> VmResult<f64> {
    Ok(normalize_time_fraction(current_serial()?.fract()))
}

pub fn current_timestamp_serial() -> VmResult<f64> {
    current_serial()
}

pub fn system_time_to_serial(time: SystemTime) -> VmResult<f64> {
    let duration = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| VmError::runtime("system time is unavailable"))?;
    Ok(OLE_AUTOMATION_UNIX_EPOCH_DAYS + duration.as_secs_f64() / SECONDS_PER_DAY)
}

pub fn current_timer_seconds() -> VmResult<f32> {
    Ok((current_time_serial()? * SECONDS_PER_DAY) as f32)
}

pub fn parse_date_serial(text: &str) -> VmResult<f64> {
    let trimmed = text.trim();
    if let Ok(serial) = trimmed.parse::<f64>() {
        return Ok(serial);
    }

    let (date_part, time_part) = split_date_time(trimmed);
    let (year, month, day) = parse_date_part(date_part)?;
    let time = match time_part {
        Some(part) => parse_time_fraction(part)?,
        None => 0.0,
    };
    Ok(civil_to_serial(year, month, day) + time)
}

pub fn format_date_serial(serial: f64) -> String {
    format_general_date(serial)
}

pub fn format_general_date(serial: f64) -> String {
    let day = serial.floor();
    let fraction = normalize_time_fraction(serial - day);
    let (year, month, day) = serial_to_civil(day as i64);
    if fraction.abs() < f64::EPSILON {
        return format!("{year:04}-{month:02}-{day:02}");
    }

    let (hours, minutes, seconds) = fraction_to_hms(fraction);
    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{seconds:02}")
}

pub fn format_date_time(serial: f64, style: DateTimeFormat) -> String {
    match style {
        DateTimeFormat::GeneralDate => format_general_date(serial),
        DateTimeFormat::LongDate => {
            let (year, month, day) = serial_to_civil(serial.floor() as i64);
            format!(
                "{}, {} {}, {}",
                weekday_name(serial, false, 1),
                month_name(month, false),
                day,
                year
            )
        }
        DateTimeFormat::ShortDate => {
            let (year, month, day) = serial_to_civil(serial.floor() as i64);
            format!("{month:02}/{day:02}/{year:04}")
        }
        DateTimeFormat::LongTime => {
            let (hours, minutes, seconds) =
                fraction_to_hms(normalize_time_fraction(serial.fract()));
            format!("{hours:02}:{minutes:02}:{seconds:02}")
        }
        DateTimeFormat::ShortTime => {
            let (hours, minutes, _) = fraction_to_hms(normalize_time_fraction(serial.fract()));
            format!("{hours:02}:{minutes:02}")
        }
    }
}

pub fn serial_to_date_only(serial: f64) -> f64 {
    serial.floor()
}

pub fn serial_to_time_only(serial: f64) -> f64 {
    normalize_time_fraction(serial.fract())
}

pub fn date_serial(year: i32, month: i32, day: i32) -> f64 {
    let (year, month) = normalize_year_month(year, month);
    civil_to_serial(year, 1, 1) + (day - 1) as f64 + day_of_year_offset(year, month, 1) as f64
}

pub fn time_serial(hour: i32, minute: i32, second: i32) -> f64 {
    let total_seconds = hour * 3_600 + minute * 60 + second;
    normalize_time_fraction(total_seconds as f64 / SECONDS_PER_DAY)
}

pub fn date_add(interval: &str, amount: i64, serial: f64) -> VmResult<f64> {
    let part = parse_interval(interval)?;
    Ok(match part {
        DatePart::Year => add_months(serial, amount * 12),
        DatePart::Quarter => add_months(serial, amount * 3),
        DatePart::Month => add_months(serial, amount),
        DatePart::WeekOfYear => serial + (amount * 7) as f64,
        DatePart::Weekday => serial + amount as f64,
        DatePart::DayOfYear | DatePart::Day => serial + amount as f64,
        DatePart::Hour => serial + (amount as f64 / 24.0),
        DatePart::Minute => serial + (amount as f64 / 1_440.0),
        DatePart::Second => serial + (amount as f64 / SECONDS_PER_DAY),
    })
}

pub fn date_diff(interval: &str, first: f64, second: f64, first_day_of_week: i32) -> VmResult<i64> {
    let part = parse_interval(interval)?;
    Ok(match part {
        DatePart::Year => {
            let (y1, _, _) = serial_to_civil(first.floor() as i64);
            let (y2, _, _) = serial_to_civil(second.floor() as i64);
            i64::from(y2 - y1)
        }
        DatePart::Quarter => {
            let (y1, m1, _) = serial_to_civil(first.floor() as i64);
            let (y2, m2, _) = serial_to_civil(second.floor() as i64);
            i64::from((y2 - y1) * 4 + quarter_of_month(m2) as i32 - quarter_of_month(m1) as i32)
        }
        DatePart::Month => {
            let (y1, m1, _) = serial_to_civil(first.floor() as i64);
            let (y2, m2, _) = serial_to_civil(second.floor() as i64);
            i64::from((y2 - y1) * 12 + m2 as i32 - m1 as i32)
        }
        DatePart::WeekOfYear => ((second.floor() - first.floor()) / 7.0).trunc() as i64,
        DatePart::Weekday | DatePart::DayOfYear | DatePart::Day => {
            (second.floor() - first.floor()) as i64
        }
        DatePart::Hour => ((second - first) * 24.0).trunc() as i64,
        DatePart::Minute => ((second - first) * 1_440.0).trunc() as i64,
        DatePart::Second => ((second - first) * SECONDS_PER_DAY).trunc() as i64,
    }
    .max(i64::MIN + i64::from(first_day_of_week == i32::MIN)))
}

pub fn date_part(interval: &str, serial: f64, first_day_of_week: i32) -> VmResult<i64> {
    let part = parse_interval(interval)?;
    Ok(match part {
        DatePart::Year => i64::from(year(serial)),
        DatePart::Quarter => i64::from(quarter(serial)),
        DatePart::Month => i64::from(month(serial)),
        DatePart::DayOfYear => i64::from(day_of_year(serial)),
        DatePart::Day => i64::from(day(serial)),
        DatePart::Weekday => i64::from(weekday(serial, first_day_of_week)),
        DatePart::WeekOfYear => i64::from(week_of_year(serial, first_day_of_week)),
        DatePart::Hour => i64::from(hour(serial)),
        DatePart::Minute => i64::from(minute(serial)),
        DatePart::Second => i64::from(second(serial)),
    })
}

pub fn year(serial: f64) -> i32 {
    serial_to_civil(serial.floor() as i64).0
}

pub fn month(serial: f64) -> u32 {
    serial_to_civil(serial.floor() as i64).1
}

pub fn day(serial: f64) -> u32 {
    serial_to_civil(serial.floor() as i64).2
}

pub fn hour(serial: f64) -> u32 {
    fraction_to_hms(normalize_time_fraction(serial.fract())).0
}

pub fn minute(serial: f64) -> u32 {
    fraction_to_hms(normalize_time_fraction(serial.fract())).1
}

pub fn second(serial: f64) -> u32 {
    fraction_to_hms(normalize_time_fraction(serial.fract())).2
}

pub fn weekday(serial: f64, first_day_of_week: i32) -> u32 {
    let first = normalize_first_day_of_week(first_day_of_week);
    let base = weekday_index_zero_based(serial);
    ((base + 7 - first) % 7 + 1) as u32
}

pub fn weekday_name(serial: f64, abbreviate: bool, first_day_of_week: i32) -> String {
    let weekday_value = weekday(serial, first_day_of_week) as usize - 1;
    let first = normalize_first_day_of_week(first_day_of_week) as usize;
    let index = (first + weekday_value) % 7;
    maybe_abbreviate(WEEKDAY_NAMES[index], abbreviate)
}

pub fn month_name(month: u32, abbreviate: bool) -> String {
    let name = MONTH_NAMES[(month.saturating_sub(1).min(11)) as usize];
    maybe_abbreviate(name, abbreviate)
}

pub fn week_of_year(serial: f64, first_day_of_week: i32) -> u32 {
    let day_of_year = day_of_year(serial) as i32 - 1;
    let jan1 = date_serial(year(serial), 1, 1);
    let jan1_weekday = weekday(jan1, first_day_of_week) as i32;
    ((day_of_year + jan1_weekday - 1) / 7 + 1) as u32
}

pub fn quarter(serial: f64) -> u32 {
    ((month(serial) - 1) / 3) + 1
}

pub fn day_of_year(serial: f64) -> u32 {
    let y = year(serial);
    let m = month(serial);
    let d = day(serial);
    (day_of_year_offset(y, m, d) + 1) as u32
}

fn current_serial() -> VmResult<f64> {
    system_time_to_serial(SystemTime::now())
}

fn parse_interval(text: &str) -> VmResult<DatePart> {
    match text.trim().to_ascii_lowercase().as_str() {
        "yyyy" => Ok(DatePart::Year),
        "q" => Ok(DatePart::Quarter),
        "m" => Ok(DatePart::Month),
        "y" => Ok(DatePart::DayOfYear),
        "d" => Ok(DatePart::Day),
        "w" => Ok(DatePart::Weekday),
        "ww" => Ok(DatePart::WeekOfYear),
        "h" => Ok(DatePart::Hour),
        "n" => Ok(DatePart::Minute),
        "s" => Ok(DatePart::Second),
        _ => Err(VmError::runtime("unsupported date interval")),
    }
}

fn split_date_time(text: &str) -> (&str, Option<&str>) {
    if let Some((date, time)) = text.split_once(' ') {
        (date, Some(time))
    } else {
        (text, None)
    }
}

fn parse_date_part(text: &str) -> VmResult<(i32, u32, u32)> {
    if let Some((year, month, day)) = parse_delimited_date(text, '-') {
        return Ok((year, month, day));
    }
    if let Some((year, month, day)) = parse_delimited_date(text, '/') {
        return Ok((year, month, day));
    }
    if let Some((day, month, year)) = parse_dotted_date(text) {
        return Ok((year, month, day));
    }

    Err(VmError::conversion("String", "Date"))
}

fn parse_delimited_date(text: &str, separator: char) -> Option<(i32, u32, u32)> {
    let parts = text.split(separator).collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }

    if parts[0].len() == 4 {
        let year = parts[0].parse().ok()?;
        let month = parts[1].parse().ok()?;
        let day = parts[2].parse().ok()?;
        Some((year, month, day))
    } else {
        let month = parts[0].parse().ok()?;
        let day = parts[1].parse().ok()?;
        let year = parts[2].parse().ok()?;
        Some((year, month, day))
    }
}

fn parse_dotted_date(text: &str) -> Option<(u32, u32, i32)> {
    let parts = text.split('.').collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

fn parse_time_fraction(text: &str) -> VmResult<f64> {
    let parts = text.split(':').collect::<Vec<_>>();
    if !(2..=3).contains(&parts.len()) {
        return Err(VmError::conversion("String", "Date"));
    }

    let hours: i64 = parts[0]
        .parse()
        .map_err(|_| VmError::conversion("String", "Date"))?;
    let minutes: i64 = parts[1]
        .parse()
        .map_err(|_| VmError::conversion("String", "Date"))?;
    let seconds: i64 = if parts.len() == 3 {
        parts[2]
            .parse()
            .map_err(|_| VmError::conversion("String", "Date"))?
    } else {
        0
    };

    Ok(normalize_time_fraction(
        (hours * 3_600 + minutes * 60 + seconds) as f64 / SECONDS_PER_DAY,
    ))
}

fn add_months(serial: f64, months: i64) -> f64 {
    let date_days = serial.floor();
    let fraction = normalize_time_fraction(serial - date_days);
    let (year, month, day) = serial_to_civil(date_days as i64);
    let total_months = i64::from(year) * 12 + i64::from(month) - 1 + months;
    let new_year = total_months.div_euclid(12) as i32;
    let new_month = total_months.rem_euclid(12) as u32 + 1;
    let new_day = day.min(days_in_month(new_year, new_month));
    civil_to_serial(new_year, new_month, new_day) + fraction
}

fn normalize_year_month(year: i32, month: i32) -> (i32, u32) {
    let total_months = year * 12 + month - 1;
    let normalized_year = total_months.div_euclid(12);
    let normalized_month = total_months.rem_euclid(12) + 1;
    (normalized_year, normalized_month as u32)
}

fn day_of_year_offset(year: i32, month: u32, day: u32) -> i64 {
    days_from_civil(year, month, day) - days_from_civil(year, 1, 1)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 30,
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn maybe_abbreviate(name: &str, abbreviate: bool) -> String {
    if abbreviate {
        name.chars().take(3).collect()
    } else {
        name.to_string()
    }
}

fn normalize_first_day_of_week(value: i32) -> i32 {
    match value {
        2..=7 => value - 1,
        _ => 0,
    }
}

fn weekday_index_zero_based(serial: f64) -> i32 {
    ((serial.floor() as i64 + 6).rem_euclid(7)) as i32
}

fn fraction_to_hms(fraction: f64) -> (u32, u32, u32) {
    let total_seconds =
        (normalize_time_fraction(fraction) * SECONDS_PER_DAY).round() as i64 % 86_400;
    let hours = total_seconds / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    (hours as u32, minutes as u32, seconds as u32)
}

fn quarter_of_month(month: u32) -> u32 {
    ((month - 1) / 3) + 1
}

fn normalize_time_fraction(fraction: f64) -> f64 {
    fraction.rem_euclid(1.0)
}

fn civil_to_serial(year: i32, month: u32, day: u32) -> f64 {
    let days = days_from_civil(year, month, day) - days_from_civil(1899, 12, 30);
    days as f64
}

pub(crate) fn serial_to_civil(serial_days: i64) -> (i32, u32, u32) {
    civil_from_days(serial_days + days_from_civil(1899, 12, 30))
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = month as i32;
    let day = day as i32;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    i64::from(era * 146_097 + day_of_era - 719_468)
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i32 + era as i32 * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year + i32::from(month <= 2);
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use crate::runtime::date::{
        DateTimeFormat, date_add, date_diff, date_part, date_serial, format_date_serial,
        format_date_time, month_name, parse_date_serial, serial_to_date_only, time_serial,
        weekday_name,
    };

    #[test]
    fn parses_and_formats_iso_dates() {
        let serial = parse_date_serial("2024-01-10").unwrap();
        assert_eq!(format_date_serial(serial), "2024-01-10");
    }

    #[test]
    fn parses_us_dates_and_time() {
        let serial = parse_date_serial("01/10/2024 12:30:00").unwrap();
        assert_eq!(format_date_serial(serial), "2024-01-10 12:30:00");
    }

    #[test]
    fn supports_date_math_and_parts() {
        let base = parse_date_serial("2024-01-10 12:34:56").unwrap();
        assert_eq!(
            format_date_serial(date_add("m", 1, base).unwrap()),
            "2024-02-10 12:34:56"
        );
        assert_eq!(
            date_diff(
                "d",
                parse_date_serial("2024-01-01").unwrap(),
                parse_date_serial("2024-01-10").unwrap(),
                1
            )
            .unwrap(),
            9
        );
        assert_eq!(date_part("q", base, 1).unwrap(), 1);
    }

    #[test]
    fn formats_serial_and_names() {
        let serial = date_serial(2024, 1, 10) + time_serial(12, 5, 0);
        assert_eq!(
            format_date_time(serial, DateTimeFormat::ShortDate),
            "01/10/2024"
        );
        assert_eq!(format_date_time(serial, DateTimeFormat::ShortTime), "12:05");
        assert_eq!(serial_to_date_only(serial), date_serial(2024, 1, 10));
        assert_eq!(month_name(1, true), "Jan");
        assert_eq!(weekday_name(serial, false, 1), "Wednesday");
    }
}
