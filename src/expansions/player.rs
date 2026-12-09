//! `player` expansion dispatch (identity, locale, ping, fallthrough).

use std::collections::BTreeMap;

use crate::expansions::player_position::direction_defaults;
use crate::expansions::{
    config_i64, config_string, player_inventory, player_position, player_stats,
};
use crate::timefmt::format_unix;
use crate::{Expansion, PlaceholderContext, PlayerSnapshot};

pub struct PlayerExpansion;

impl Expansion for PlayerExpansion {
    fn identifier(&self) -> &str {
        "player"
    }

    fn author(&self) -> &str {
        "Sunrise"
    }

    fn version(&self) -> &str {
        "2.0.9"
    }

    fn defaults(&self) -> BTreeMap<String, toml::Value> {
        let mut defaults = BTreeMap::new();

        for (key, value) in [
            ("ping_color.high", "&a"),
            ("ping_color.medium", "&e"),
            ("ping_color.low", "&c"),
        ] {
            defaults.insert(key.to_string(), toml::Value::String(value.to_string()));
        }

        defaults.insert("ping_value.medium".to_string(), toml::Value::Integer(100));
        defaults.insert("ping_value.high".to_string(), toml::Value::Integer(200));

        for (name, label) in direction_defaults() {
            defaults.insert(
                format!("direction.{name}"),
                toml::Value::String(label.to_string()),
            );
        }

        defaults
    }

    fn on_request(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        if let Some(target) = params.strip_prefix("ping_") {
            return Some(ping(context, target, false));
        }

        if let Some(target) = params.strip_prefix("colored_ping_") {
            return Some(ping(context, target, true));
        }

        let Some(player) = context.player else {
            return Some(String::new());
        };

        if let Some(value) = identity(context, player, params) {
            return Some(value);
        }

        if let Some(node) = params.strip_prefix("has_permission_") {
            let allowed = player
                .permissions
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(node));
            return Some(context.boolean(allowed));
        }

        if let Some(effect) = params.strip_prefix("has_potioneffect_") {
            let node = format!("potioneffect.{effect}");
            let active = player
                .permissions
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(&node));
            return Some(context.boolean(active));
        }

        player_position::resolve_position(player, params, context.config)
            .or_else(|| player_stats::resolve_stats(player, params, context.config))
            .or_else(|| player_inventory::resolve_inventory(player, params, context.config))
    }
}

fn identity(
    context: &PlaceholderContext<'_>,
    player: &PlayerSnapshot,
    params: &str,
) -> Option<String> {
    let display = if player.display_name.is_empty() {
        player.name.clone()
    } else {
        player.display_name.clone()
    };

    match params {
        "name" => Some(player.name.clone()),
        "uuid" => Some(player.uuid.clone()),
        "displayname" | "list_name" | "custom_name" => Some(display),
        "has_played_before" => Some(context.boolean(player.has_played_before)),
        "online" => Some(context.boolean(player.online)),
        "is_whitelisted" | "whitelisted" => Some(context.boolean(player.whitelisted)),
        "is_banned" | "banned" => Some(context.boolean(player.banned)),
        "is_op" | "op" => Some(context.boolean(player.op)),
        "first_played" | "first_join" => Some(player.first_played.to_string()),
        "last_played" | "last_join" => Some(player.last_played.to_string()),
        "first_played_formatted" | "first_join_date" => {
            Some(format_unix(&context.config.date_format, player.first_played / 1_000).ok()?)
        }
        "last_played_formatted" | "last_join_date" => {
            Some(format_unix(&context.config.date_format, player.last_played / 1_000).ok()?)
        }
        "locale" => Some(player.locale.clone()),
        "locale_country" | "locale_display_country" => Some(locale_part(&player.locale, 1)),
        "locale_display_name" => Some(player.locale.clone()),
        "locale_short" => Some(locale_part(&player.locale, 0)),
        "server" | "servername" => Some(player.server.clone()),
        _ => bed(player, params),
    }
}

fn bed(player: &PlayerSnapshot, params: &str) -> Option<String> {
    let rest = params.strip_prefix("bed_")?;
    let bed = player.bed_spawn.as_ref();

    match (rest, bed) {
        ("world", Some(bed)) => Some(bed.world.clone()),
        ("x", Some(bed)) => Some(crate::expansions::java_double(bed.x)),
        ("y", Some(bed)) => Some(crate::expansions::java_double(bed.y)),
        ("z", Some(bed)) => Some(crate::expansions::java_double(bed.z)),
        ("world", None) => Some(String::new()),
        ("x" | "y" | "z", None) => Some("0".to_string()),
        _ => None,
    }
}

fn locale_part(locale: &str, index: usize) -> String {
    locale.split('_').nth(index).unwrap_or_default().to_string()
}

fn ping(context: &PlaceholderContext<'_>, target: &str, colored: bool) -> String {
    let value = context
        .player
        .filter(|player| player.name.eq_ignore_ascii_case(target))
        .map(|player| player.ping_ms)
        .unwrap_or(0);

    if !colored {
        return value.to_string();
    }

    let medium = config_i64(context.config, "player", "ping_value.medium", 100);
    let high = config_i64(context.config, "player", "ping_value.high", 200);
    let key = if i64::from(value) > high {
        "ping_color.high"
    } else if i64::from(value) > medium {
        "ping_color.medium"
    } else {
        "ping_color.low"
    };
    let color = config_string(
        context.config,
        "player",
        key,
        match key {
            "ping_color.high" => "&a",
            "ping_color.medium" => "&e",
            _ => "&c",
        },
    );
    format!("{color}{value}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{PapiConfig, ServerSnapshot};

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            id: 1,
            name: "Alex".to_string(),
            display_name: String::new(),
            uuid: "uuid".to_string(),
            online: true,
            first_played: 1_700_000_000_000,
            last_played: 1_700_000_000_000,
            locale: "en_US".to_string(),
            ping_ms: 150,
            permissions: BTreeSet::from(["essentials.fly".to_string()]),
            ..PlayerSnapshot::default()
        }
    }

    #[test]
    fn player_name_offline() {
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let context = PlaceholderContext::new(&server, &config);
        assert_eq!(
            PlayerExpansion.on_request(&context, "name"),
            Some(String::new())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "ping_Alex"),
            Some("0".to_string())
        );
    }

    #[test]
    fn player_display_name_fallback() {
        let player = player();
        let config = PapiConfig {
            date_format: "yyyy-MM-dd".to_string(),
            ..PapiConfig::default()
        };
        let server = ServerSnapshot::default();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));

        assert_eq!(
            PlayerExpansion.on_request(&context, "displayname"),
            Some("Alex".to_string())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "list_name"),
            Some("Alex".to_string())
        );
    }

    #[test]
    fn player_offline_flags() {
        let player = player();
        let config = PapiConfig::default();
        let server = ServerSnapshot::default();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));

        assert_eq!(
            PlayerExpansion.on_request(&context, "online"),
            Some("true".to_string())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "is_op"),
            Some("false".to_string())
        );
    }

    #[test]
    fn player_join_dates_use_config_format() {
        let player = player();
        let config = PapiConfig {
            date_format: "yyyy-MM-dd".to_string(),
            ..PapiConfig::default()
        };
        let server = ServerSnapshot::default();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));

        assert_eq!(
            PlayerExpansion.on_request(&context, "first_join_date"),
            Some("2023-11-14".to_string())
        );
    }

    #[test]
    fn player_permission_lookup() {
        let player = player();
        let config = PapiConfig::default();
        let server = ServerSnapshot::default();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));

        assert_eq!(
            PlayerExpansion.on_request(&context, "has_permission_essentials.fly"),
            Some("true".to_string())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "has_potioneffect_speed"),
            Some("false".to_string())
        );
    }

    #[test]
    fn player_ping_thresholds() {
        let player = player();
        let config = PapiConfig::default();
        let server = ServerSnapshot::default();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));

        assert_eq!(
            PlayerExpansion.on_request(&context, "ping_Alex"),
            Some("150".to_string())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "colored_ping_Alex"),
            Some("&e150".to_string())
        );
        assert_eq!(
            PlayerExpansion.on_request(&context, "colored_ping_Unknown"),
            Some("&c0".to_string())
        );
    }
}
