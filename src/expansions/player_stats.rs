//! `player` vitals, state flags and world-time placeholders.

use crate::expansions::{java_double, java_float, world_clock_12, world_clock_24};
use crate::{PapiConfig, PlayerSnapshot};

pub(crate) fn resolve_stats(
    player: &PlayerSnapshot,
    key: &str,
    config: &PapiConfig,
) -> Option<String> {
    let boolean = |value| Some(config.boolean(value));

    match key {
        "health" => Some(java_double(player.health)),
        "health_rounded" => Some((player.health.round() as i64).to_string()),
        "health_scale" => Some(java_double(scale(player.health, player.max_health))),
        "max_health" => Some(java_double(player.max_health)),
        "max_health_rounded" => Some((player.max_health.round() as i64).to_string()),
        "absorption" => Some(java_double(player.absorption)),
        "food_level" => Some(player.food_level.to_string()),
        "saturation" => Some(java_double(player.saturation)),
        "air" => Some(player.air.to_string()),
        "remaining_air" => Some(player.remaining_air.to_string()),
        "max_air" => Some(player.max_air.to_string()),
        "exp" => Some(java_double(player.exp)),
        "current_exp" => Some(((player.exp * 100.0).round() as i64).to_string()),
        "total_exp" => Some(player.total_exp.to_string()),
        "exp_to_level" => Some(exp_to_level(player.level, player.exp)),
        "level" => Some(player.level.to_string()),
        "last_damage" => Some(java_double(player.last_damage)),
        "no_damage_ticks" => Some(player.no_damage_ticks.to_string()),
        "sleep_ticks" => Some(player.sleep_ticks.to_string()),
        "ticks_lived" => Some(player.ticks_lived.to_string()),
        "seconds_lived" => Some((player.ticks_lived / 20).to_string()),
        "minutes_lived" => Some((player.ticks_lived / 1_200).to_string()),
        "time" | "world_time" => Some(player.world_time.to_string()),
        "time_offset" => Some(player.time_offset.to_string()),
        "world_time_12" => Some(world_clock_12(player.world_time + player.time_offset)),
        "world_time_24" => Some(world_clock_24(player.world_time + player.time_offset)),
        "weather_duration" => Some(player.weather_duration.to_string()),
        "thunder_duration" => Some(player.thunder_duration.to_string()),
        "gamemode" => Some(player.gamemode.clone()),
        "allow_flight" => boolean(player.allow_flight),
        "can_pickup_items" => boolean(player.can_pickup_items),
        "is_flying" => boolean(player.is_flying),
        "is_sleeping" => boolean(player.sleeping),
        "is_sneaking" => boolean(player.sneaking),
        "is_sprinting" => boolean(player.sprinting),
        "is_leashed" => boolean(player.leashed),
        "is_inside_vehicle" => boolean(player.inside_vehicle),
        "is_conversing" => boolean(player.conversing),
        "is_dead" => boolean(player.dead),
        "fly_speed" => Some(java_float(player.fly_speed)),
        "walk_speed" => Some(java_float(player.walk_speed)),
        "ip" => Some(String::new()),
        _ => None,
    }
}

fn scale(value: f64, max: f64) -> f64 {
    if max <= 0.0 { 0.0 } else { value / max * 10.0 }
}

fn exp_to_level(level: i32, progress: f64) -> String {
    let needed = match level {
        level if level >= 30 => 112 + (level - 30) * 9,
        level if level >= 15 => 37 + (level - 15) * 5,
        level => 7 + level * 2,
    };
    (((1.0 - progress.clamp(0.0, 1.0)) * f64::from(needed)).ceil() as i64).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            health: 19.5,
            max_health: 20.0,
            absorption: 2.0,
            food_level: 18,
            saturation: 4.5,
            air: 200,
            max_air: 300,
            remaining_air: 100,
            exp: 0.5,
            level: 10,
            total_exp: 1000,
            gamemode: "SURVIVAL".to_string(),
            is_flying: true,
            sneaking: true,
            world_time: 6_000,
            time_offset: 0,
            fly_speed: 0.05,
            walk_speed: 0.2,
            ..PlayerSnapshot::default()
        }
    }

    #[test]
    fn player_health_rounding() {
        let config = PapiConfig::default();
        let player = player();
        assert_eq!(
            resolve_stats(&player, "health", &config),
            Some("19.5".into())
        );
        assert_eq!(
            resolve_stats(&player, "health_rounded", &config),
            Some("20".into())
        );
        assert_eq!(
            resolve_stats(&player, "health_scale", &config),
            Some("9.75".into())
        );
    }

    #[test]
    fn player_exp_to_level() {
        let config = PapiConfig::default();
        assert_eq!(
            resolve_stats(&player(), "exp_to_level", &config),
            Some("14".into())
        );
    }

    #[test]
    fn player_state_flags() {
        let config = PapiConfig::default();
        assert_eq!(
            resolve_stats(&player(), "is_flying", &config),
            Some("true".into())
        );
        assert_eq!(
            resolve_stats(&player(), "is_dead", &config),
            Some("false".into())
        );
    }

    #[test]
    fn player_world_time_formats() {
        let config = PapiConfig::default();
        let player = player();
        assert_eq!(
            resolve_stats(&player, "world_time_24", &config),
            Some("12:00".into())
        );
        assert_eq!(
            resolve_stats(&player, "world_time_12", &config),
            Some("12:00 PM".into())
        );
    }
}
