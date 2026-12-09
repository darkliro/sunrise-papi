//! Java-compatible date and duration formatting.
//!
//! Upstream PAPI and its `server` expansion use Java `SimpleDateFormat` / `DateTimeFormatter`
//! patterns (`MM/dd/yy HH:mm:ss`), not `strftime`. This module implements the subset those
//! patterns use, in UTC, and rejects unknown pattern letters at compile time.
//!
//! Duration helpers mirror `TimeUtil` and the server expansion's configurable-suffix formatter.

use crate::PapiError;

const MONTHS: [&str; 12] = [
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

const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Compiled Java `SimpleDateFormat` subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaDateFormat {
    tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Literal(String),
    Year(usize),
    Month(usize),
    Day(usize),
    Hour24(usize),
    Hour12(usize),
    Minute(usize),
    Second(usize),
    AmPm,
    Weekday(usize),
}

impl JavaDateFormat {
    pub fn new(pattern: &str) -> Result<Self, PapiError> {
        let mut tokens = Vec::new();
        let mut chars = pattern.chars().peekable();

        while let Some(current) = chars.next() {
            if current == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    tokens.push(Token::Literal("'".to_string()));
                    continue;
                }

                let mut literal = String::new();
                let mut closed = false;

                while let Some(quoted) = chars.next() {
                    if quoted == '\'' {
                        if chars.peek() == Some(&'\'') {
                            chars.next();
                            literal.push('\'');
                        } else {
                            closed = true;
                            break;
                        }
                    } else {
                        literal.push(quoted);
                    }
                }

                if !closed {
                    return Err(PapiError::Config(format!(
                        "unterminated quoted literal in date pattern `{pattern}`"
                    )));
                }

                tokens.push(Token::Literal(literal));
                continue;
            }

            if current.is_ascii_alphabetic() {
                let mut count = 1usize;
                while chars.peek() == Some(&current) {
                    chars.next();
                    count += 1;
                }
                tokens.push(pattern_token(current, count, pattern)?);
                continue;
            }

            tokens.push(Token::Literal(current.to_string()));
        }

        Ok(Self { tokens })
    }

    pub fn format_unix(&self, unix_secs: i64) -> String {
        let days = unix_secs.div_euclid(86_400);
        let second_of_day = unix_secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let hour = second_of_day / 3_600;
        let minute = (second_of_day / 60) % 60;
        let second = second_of_day % 60;
        let weekday = (days + 4).rem_euclid(7) as usize;

        let mut out = String::new();

        for token in &self.tokens {
            match token {
                Token::Literal(text) => out.push_str(text),
                Token::Year(width) => {
                    if *width == 2 {
                        out.push_str(&format!("{:02}", year.rem_euclid(100)));
                    } else {
                        out.push_str(&format!("{year:0width$}"));
                    }
                }
                Token::Month(width) => match width {
                    1 => out.push_str(&month.to_string()),
                    2 => out.push_str(&format!("{month:02}")),
                    3 => out.push_str(MONTHS_SHORT[(month - 1) as usize]),
                    _ => out.push_str(MONTHS[(month - 1) as usize]),
                },
                Token::Day(width) => {
                    if *width == 1 {
                        out.push_str(&day.to_string());
                    } else {
                        out.push_str(&format!("{day:02}"));
                    }
                }
                Token::Hour24(width) => {
                    if *width == 1 {
                        out.push_str(&hour.to_string());
                    } else {
                        out.push_str(&format!("{hour:02}"));
                    }
                }
                Token::Hour12(width) => {
                    let hour12 = match hour % 12 {
                        0 => 12,
                        value => value,
                    };
                    if *width == 1 {
                        out.push_str(&hour12.to_string());
                    } else {
                        out.push_str(&format!("{hour12:02}"));
                    }
                }
                Token::Minute(width) => {
                    if *width == 1 {
                        out.push_str(&minute.to_string());
                    } else {
                        out.push_str(&format!("{minute:02}"));
                    }
                }
                Token::Second(width) => {
                    if *width == 1 {
                        out.push_str(&second.to_string());
                    } else {
                        out.push_str(&format!("{second:02}"));
                    }
                }
                Token::AmPm => out.push_str(if hour < 12 { "AM" } else { "PM" }),
                Token::Weekday(width) => {
                    if *width == 3 {
                        out.push_str(WEEKDAYS_SHORT[weekday]);
                    } else {
                        out.push_str(WEEKDAYS[weekday]);
                    }
                }
            }
        }

        out
    }
}

/// Compile and apply a Java date pattern in one call.
pub fn format_unix(pattern: &str, unix_secs: i64) -> Result<String, PapiError> {
    Ok(JavaDateFormat::new(pattern)?.format_unix(unix_secs))
}

fn pattern_token(letter: char, count: usize, pattern: &str) -> Result<Token, PapiError> {
    let token = match letter {
        'y' if (1..=4).contains(&count) => Token::Year(count),
        'M' if (1..=4).contains(&count) => Token::Month(count),
        'd' if (1..=2).contains(&count) => Token::Day(count),
        'H' if (1..=2).contains(&count) => Token::Hour24(count),
        'h' if (1..=2).contains(&count) => Token::Hour12(count),
        'm' if (1..=2).contains(&count) => Token::Minute(count),
        's' if (1..=2).contains(&count) => Token::Second(count),
        'a' if count == 1 => Token::AmPm,
        'E' if (3..=4).contains(&count) => Token::Weekday(count),
        _ => {
            return Err(PapiError::Config(format!(
                "unsupported pattern letter `{letter}` (x{count}) in date pattern `{pattern}`"
            )));
        }
    };

    Ok(token)
}

// Howard Hinnant's civil-from-days algorithm; `days` is days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;

    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Component requested by [`get_remaining`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeFormat {
    Days,
    Hours,
    Minutes,
    Seconds,
}

/// Singular component of a duration, matching `TimeUtil.getRemaining`.
pub fn get_remaining(seconds: i64, unit: TimeFormat) -> String {
    let value = match unit {
        TimeFormat::Days => seconds / 86_400,
        TimeFormat::Hours => (seconds / 3_600) % 24,
        TimeFormat::Minutes => (seconds / 60) % 60,
        TimeFormat::Seconds => seconds % 60,
    };

    value.to_string()
}

/// `1d 2h 3m 4s`, zero units omitted (upstream `TimeUtil.getTime`).
pub fn get_time(seconds: i64) -> String {
    let mut minutes = seconds / 60;
    let mut hours = minutes / 60;
    let days = hours / 24;

    let seconds = seconds % 60;
    minutes %= 60;
    hours %= 24;

    let mut parts = Vec::new();

    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if seconds > 0 {
        parts.push(format!("{seconds}s"));
    }

    parts.join(" ")
}

/// Configurable unit suffixes for the server expansion's duration formatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeSuffixes {
    pub week: String,
    pub day: String,
    pub hour: String,
    pub minute: String,
    pub second: String,
}

impl Default for TimeSuffixes {
    fn default() -> Self {
        Self {
            week: "w".to_string(),
            day: "d".to_string(),
            hour: "h".to_string(),
            minute: "m".to_string(),
            second: "s".to_string(),
        }
    }
}

/// `#w #d #h #m #s`, zero units omitted (server expansion `TimeFormatter`).
pub fn format_time_in_seconds(seconds: i64, suffixes: &TimeSuffixes) -> String {
    let mut minutes = seconds / 60;
    let mut hours = minutes / 60;
    let mut days = hours / 24;
    let weeks = days / 7;

    let seconds = seconds % 60;
    minutes %= 60;
    hours %= 24;
    days %= 7;

    let mut parts = Vec::new();

    if weeks > 0 {
        parts.push(format!("{weeks}{}", suffixes.week));
    }
    if days > 0 {
        parts.push(format!("{days}{}", suffixes.day));
    }
    if hours > 0 {
        parts.push(format!("{hours}{}", suffixes.hour));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}{}", suffixes.minute));
    }
    if seconds > 0 {
        parts.push(format!("{seconds}{}", suffixes.second));
    }

    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_common_patterns() {
        assert_eq!(
            format_unix("MM/dd/yy HH:mm:ss", 0).unwrap(),
            "01/01/70 00:00:00"
        );
        assert_eq!(
            format_unix("yyyy-MM-dd HH:mm:ss", 0).unwrap(),
            "1970-01-01 00:00:00"
        );
        assert_eq!(
            format_unix("EEEE, MMMM d, yyyy", 1_700_000_000).unwrap(),
            "Tuesday, November 14, 2023"
        );
        assert_eq!(
            format_unix("yyyy 'at' h:mm a", 1_700_000_000).unwrap(),
            "2023 at 10:13 PM"
        );
    }

    #[test]
    fn rejects_unknown_or_unterminated_patterns() {
        assert!(JavaDateFormat::new("yyyy-MM-dd q").is_err());
        assert!(JavaDateFormat::new("yyyy 'oops").is_err());
        assert!(JavaDateFormat::new("yyyy-MM-dd").is_ok());
    }

    #[test]
    fn durations() {
        assert_eq!(get_time(0), "");
        assert_eq!(get_time(90_061), "1d 1h 1m 1s");
        assert_eq!(get_remaining(90_061, TimeFormat::Days), "1");
        assert_eq!(get_remaining(90_061, TimeFormat::Hours), "1");
        assert_eq!(get_remaining(90_061, TimeFormat::Minutes), "1");
        assert_eq!(get_remaining(90_061, TimeFormat::Seconds), "1");
        assert_eq!(
            format_time_in_seconds(
                2 * 604_800 + 3 * 86_400 + 4 * 3_600 + 5 * 60 + 6,
                &TimeSuffixes::default()
            ),
            "2w 3d 4h 5m 6s"
        );
    }
}
