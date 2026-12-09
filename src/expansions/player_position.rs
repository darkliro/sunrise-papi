//! `player` location placeholders.

use crate::expansions::{config_string, java_double};
use crate::{PapiConfig, PlayerSnapshot};

const DIRECTIONS: [&str; 8] = [
    "south",
    "south_west",
    "west",
    "north_west",
    "north",
    "north_east",
    "east",
    "south_east",
];

pub(crate) fn resolve_position(
    player: &PlayerSnapshot,
    key: &str,
    config: &PapiConfig,
) -> Option<String> {
    let position = &player.position;

    match key {
        "world" => Some(player.world.clone()),
        "world_type" => Some(player.world_type.clone()),
        "server" | "servername" => Some(player.server.clone()),
        "x" => Some(java_double(position.x)),
        "y" => Some(java_double(position.y)),
        "z" => Some(java_double(position.z)),
        "x_long" => Some((position.x.floor() as i64).to_string()),
        "y_long" => Some((position.y.floor() as i64).to_string()),
        "z_long" => Some((position.z.floor() as i64).to_string()),
        "yaw" => Some(crate::expansions::java_float(position.yaw)),
        "pitch" => Some(crate::expansions::java_float(position.pitch)),
        "direction" | "direction_xz" => Some(direction(position.yaw, config)),
        "biome" => Some(player.biome.clone()),
        "biome_capitalized" => Some(capitalize(&player.biome)),
        "light_level" => Some(player.light_level.to_string()),
        _ => compass(player, key),
    }
}

fn direction(yaw: f32, config: &PapiConfig) -> String {
    let normalized = yaw.rem_euclid(360.0);
    let index = ((normalized + 22.5) / 45.0).floor() as usize % DIRECTIONS.len();
    let key = DIRECTIONS[index];
    config_string(config, "player", &format!("direction.{key}"), key)
}

fn compass(player: &PlayerSnapshot, key: &str) -> Option<String> {
    let rest = key.strip_prefix("compass_")?;
    let target = player.compass_target.as_ref();

    match (rest, target) {
        ("world", Some(target)) => Some(target.world.clone()),
        ("x", Some(target)) => Some(java_double(target.x)),
        ("y", Some(target)) => Some(java_double(target.y)),
        ("z", Some(target)) => Some(java_double(target.z)),
        ("world", None) => Some(String::new()),
        ("x" | "y" | "z", None) => Some("0".to_string()),
        _ => None,
    }
}

fn capitalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;

    for ch in text.chars() {
        if ch == '_' {
            out.push(' ');
            start = true;
        } else if start {
            out.extend(ch.to_uppercase());
            start = false;
        } else {
            out.push(ch);
        }
    }

    out
}

pub(crate) fn direction_defaults() -> Vec<(&'static str, &'static str)> {
    DIRECTIONS.iter().map(|name| (*name, *name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Position;

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            world: "world".to_string(),
            world_type: "NORMAL".to_string(),
            server: "survival".to_string(),
            biome: "snowy_plains".to_string(),
            light_level: 12,
            position: Position {
                world: "world".to_string(),
                x: 1.25,
                y: 64.0,
                z: -3.5,
                yaw: 90.0,
                pitch: -10.0,
            },
            ..PlayerSnapshot::default()
        }
    }

    #[test]
    fn player_coords_rounding() {
        let config = PapiConfig::default();
        let player = player();
        assert_eq!(resolve_position(&player, "x", &config), Some("1.25".into()));
        assert_eq!(resolve_position(&player, "y", &config), Some("64.0".into()));
        assert_eq!(
            resolve_position(&player, "x_long", &config),
            Some("1".into())
        );
        assert_eq!(
            resolve_position(&player, "z_long", &config),
            Some("-4".into())
        );
    }

    #[test]
    fn player_direction_names_configurable() {
        let mut config = PapiConfig::default();
        config.expansions.insert(
            "player".to_string(),
            std::collections::BTreeMap::from([(
                "direction.west".to_string(),
                toml::Value::String("Ouest".to_string()),
            )]),
        );
        assert_eq!(
            resolve_position(&player(), "direction", &config),
            Some("Ouest".into())
        );
    }

    #[test]
    fn player_compass_missing() {
        let config = PapiConfig::default();
        let mut player = player();
        assert_eq!(
            resolve_position(&player, "compass_x", &config),
            Some("0".into())
        );
        player.compass_target = Some(Position {
            world: "world".to_string(),
            x: 8.0,
            y: 70.0,
            z: 9.0,
            ..Position::default()
        });
        assert_eq!(
            resolve_position(&player, "compass_x", &config),
            Some("8.0".into())
        );
        assert_eq!(
            resolve_position(&player, "compass_world", &config),
            Some("world".into())
        );
    }
}
