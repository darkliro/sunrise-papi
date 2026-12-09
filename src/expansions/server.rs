//! `server` expansion.

use std::collections::BTreeMap;

use crate::expansions::config_string;
use crate::timefmt::{TimeSuffixes, format_time_in_seconds, format_unix};
use crate::{Expansion, PapiConfig, PlaceholderContext};

pub struct ServerExpansion;

impl Expansion for ServerExpansion {
    fn identifier(&self) -> &str {
        "server"
    }

    fn author(&self) -> &str {
        "Sunrise"
    }

    fn version(&self) -> &str {
        "2.1.0"
    }

    fn defaults(&self) -> BTreeMap<String, toml::Value> {
        let mut defaults = BTreeMap::new();

        for (key, value) in [
            ("tps.color.high", "&a"),
            ("tps.color.medium", "&e"),
            ("tps.color.low", "&c"),
            ("tps.separator", "§7, "),
            ("time.week", "w"),
            ("time.day", "d"),
            ("time.hour", "h"),
            ("time.minute", "m"),
            ("time.second", "s"),
        ] {
            defaults.insert(key.to_string(), toml::Value::String(value.to_string()));
        }

        defaults
    }

    fn on_request(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        let server = context.server;

        match params {
            "online" => Some(server.online.to_string()),
            "max_players" => Some(server.max_players.to_string()),
            "unique_joins" => Some(server.unique_joins.to_string()),
            "has_whitelist" => Some(context.boolean(server.has_whitelist)),
            "name" => Some(server.name.clone()),
            "variant" => Some(server.variant.clone()),
            "version" => Some(server.version.clone()),
            "build" => Some(server.build.clone()),
            "version_build" | "version_full" => {
                Some(format!("{} {}", server.version, server.build))
            }
            "ram_used" => Some(server.ram_used_mb.to_string()),
            "ram_free" => Some(server.ram_free_mb.to_string()),
            "ram_total" => Some(server.ram_total_mb.to_string()),
            "ram_max" => Some(server.ram_max_mb.to_string()),
            "uptime" => Some(format_time_in_seconds(
                server.uptime_secs,
                &suffixes(context.config),
            )),
            "total_chunks" => Some(server.total_chunks.to_string()),
            "total_entities" => Some(server.total_entities.to_string()),
            "total_living_entities" => Some(server.total_living_entities.to_string()),
            "tps" => Some(
                server
                    .tps
                    .iter()
                    .map(|sample| format_tps(*sample, false, false, context.config))
                    .collect::<Vec<_>>()
                    .join(&config_string(
                        context.config,
                        "server",
                        "tps.separator",
                        "§7, ",
                    )),
            ),
            "tps_percent" => Some(
                server
                    .tps
                    .iter()
                    .map(|sample| format_tps(*sample, true, false, context.config))
                    .collect::<Vec<_>>()
                    .join(&config_string(
                        context.config,
                        "server",
                        "tps.separator",
                        "§7, ",
                    )),
            ),
            _ => {
                if let Some(rest) = params.strip_prefix("tps_") {
                    return tps_variant(context, rest);
                }
                if let Some(pattern) = params.strip_prefix("time_") {
                    let pattern = context.resolve_nested(pattern);
                    return Some(
                        format_unix(&pattern, context.now_unix)
                            .unwrap_or_else(|_| "invalid date format".to_string()),
                    );
                }
                if let Some(value) = params.strip_prefix("countdown_") {
                    let value = context.resolve_nested(value);
                    return Some(countdown(context.now_unix, &value, false));
                }
                if let Some(value) = params.strip_prefix("countup_") {
                    let value = context.resolve_nested(value);
                    return Some(countdown(context.now_unix, &value, true));
                }
                None
            }
        }
    }
}

fn suffixes(config: &PapiConfig) -> TimeSuffixes {
    TimeSuffixes {
        week: config_string(config, "server", "time.week", "w"),
        day: config_string(config, "server", "time.day", "d"),
        hour: config_string(config, "server", "time.hour", "h"),
        minute: config_string(config, "server", "time.minute", "m"),
        second: config_string(config, "server", "time.second", "s"),
    }
}

fn tps_variant(context: &PlaceholderContext<'_>, rest: &str) -> Option<String> {
    let mut parts = rest.split('_');
    let sample = parts.next()?;
    let index = match sample {
        "1" | "one" => 0,
        "5" | "five" => 1,
        "15" | "fifteen" => 2,
        _ => return None,
    };

    let mut percent = false;
    let mut colored = false;

    for part in parts {
        match part {
            "percent" => percent = true,
            "colored" => colored = true,
            _ => return None,
        }
    }

    let value = *context.server.tps.get(index)?;
    Some(format_tps(value, percent, colored, context.config))
}

fn format_tps(sample: f64, percent: bool, colored: bool, config: &PapiConfig) -> String {
    if percent {
        let value = (100.0 / 20.0 * sample).round().clamp(0.0, 100.0) as i64;
        let text = value.to_string();
        return if colored {
            format!("{}{text}", tps_color(sample, config))
        } else {
            text
        };
    }

    let rounded = (sample.min(20.0) * 10.0).round() / 10.0;
    let mut text = format!("{rounded:.1}");
    if sample > 20.0 {
        text.push('*');
    }

    if colored {
        format!("{}{text}", tps_color(sample, config))
    } else {
        text
    }
}

fn tps_color(sample: f64, config: &PapiConfig) -> String {
    let key = if sample > 18.0 {
        "tps.color.high"
    } else if sample > 16.0 {
        "tps.color.medium"
    } else {
        "tps.color.low"
    };
    config_string(
        config,
        "server",
        key,
        match key {
            "tps.color.high" => "&a",
            "tps.color.medium" => "&e",
            _ => "&c",
        },
    )
}

fn countdown(now: i64, value: &str, count_up: bool) -> String {
    let Ok(target) = value.parse::<i64>() else {
        return "invalid date format".to_string();
    };

    let seconds = if count_up { now - target } else { target - now };
    if seconds <= 0 {
        return "0".to_string();
    }

    let suffixes = TimeSuffixes::default();
    format_time_in_seconds(seconds, &suffixes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerSnapshot;

    fn server() -> ServerSnapshot {
        ServerSnapshot {
            name: "Sunrise".to_string(),
            variant: "sunrise".to_string(),
            version: "1.21".to_string(),
            build: "42".to_string(),
            online: 12,
            max_players: 100,
            unique_joins: 1_234,
            has_whitelist: true,
            tps: [19.9, 20.0, 21.0],
            uptime_secs: 90_061,
            ram_used_mb: 512,
            ram_free_mb: 128,
            ram_total_mb: 640,
            ram_max_mb: 1_024,
            total_chunks: 10,
            total_entities: 20,
            total_living_entities: 15,
        }
    }

    fn context() -> (ServerSnapshot, PapiConfig) {
        let config = PapiConfig {
            date_format: "yyyy-MM-dd".to_string(),
            ..PapiConfig::default()
        };
        (server(), config)
    }

    #[test]
    fn server_counts() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "online"),
            Some("12".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "max_players"),
            Some("100".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "has_whitelist"),
            Some("true".into())
        );
    }

    #[test]
    fn tps_round_and_cap() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_1"),
            Some("19.9".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_5"),
            Some("20.0".into())
        );
    }

    #[test]
    fn tps_star_above_20() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_15"),
            Some("20.0*".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "tps"),
            Some("19.9§7, 20.0§7, 20.0*".into())
        );
    }

    #[test]
    fn tps_percent_clamp() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_percent"),
            Some("100§7, 100§7, 100".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_15_percent"),
            Some("100".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_1_percent"),
            Some("100".into())
        );
    }

    #[test]
    fn tps_color_thresholds() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_1_colored"),
            Some("&a19.9".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "tps_5_colored"),
            Some("&a20.0".into())
        );
    }

    #[test]
    fn server_ram_units() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "ram_used"),
            Some("512".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "ram_max"),
            Some("1024".into())
        );
    }

    #[test]
    fn server_uptime() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "uptime"),
            Some("1d 1h 1m 1s".into())
        );
    }

    #[test]
    fn server_version_fields() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "version_full"),
            Some("1.21 42".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "total_chunks"),
            Some("10".into())
        );
    }

    #[test]
    fn server_time_pattern() {
        let (server, config) = context();
        let mut context = PlaceholderContext::new(&server, &config);
        context.now_unix = 0;
        assert_eq!(
            ServerExpansion.on_request(&context, "time_yyyy-MM-dd"),
            Some("1970-01-01".into())
        );
    }

    #[test]
    fn countdown_past_is_zero() {
        let (server, config) = context();
        let mut context = PlaceholderContext::new(&server, &config);
        context.now_unix = 0;
        assert_eq!(
            ServerExpansion.on_request(&context, "countdown_-10"),
            Some("0".into())
        );
        assert_eq!(
            ServerExpansion.on_request(&context, "countup_10"),
            Some("0".into())
        );
    }

    #[test]
    fn countup_future_is_zero() {
        let (server, config) = context();
        let mut context = PlaceholderContext::new(&server, &config);
        context.now_unix = 0;
        assert_eq!(
            ServerExpansion.on_request(&context, "countup_-90"),
            Some("1m 30s".into())
        );
    }

    #[test]
    fn invalid_date_format() {
        let (server, config) = context();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            ServerExpansion.on_request(&context, "time_qq"),
            Some("invalid date format".into())
        );
    }
}
