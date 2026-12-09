//! First-party expansions (upstream `Player`, `Server`, `Vault`, `Essentials`, `TAB`).

pub mod essentials;
pub mod player;
pub mod server;
pub mod tab;
pub mod vault;

mod player_inventory;
mod player_position;
mod player_stats;

use std::sync::Arc;

use crate::bridge::{EconomyProvider, EssentialsProvider, PermissionProvider, TabProvider};
use crate::registry::PapiRegistry;
use crate::{Expansion, ExpansionType, PapiConfig, RegistrationContext};

/// Provider handles injected into the built-in expansions during wiring.
#[derive(Default)]
pub struct BuiltinProviders {
    pub economy: Option<Arc<dyn EconomyProvider>>,
    pub permission: Option<Arc<dyn PermissionProvider>>,
    pub essentials: Option<Arc<dyn EssentialsProvider>>,
    pub tab: Option<Arc<dyn TabProvider>>,
}

/// Register every built-in expansion whose provider requirement is satisfied.
pub fn register_builtins(
    registry: &PapiRegistry,
    config: &mut PapiConfig,
    ctx: &RegistrationContext<'_>,
    providers: BuiltinProviders,
) -> usize {
    let mut expansions: Vec<Arc<dyn Expansion>> = vec![
        Arc::new(player::PlayerExpansion),
        Arc::new(server::ServerExpansion),
    ];

    expansions.push(Arc::new(vault::VaultExpansion::new(
        providers.economy,
        providers.permission,
    )));

    if let Some(provider) = providers.essentials {
        expansions.push(Arc::new(essentials::EssentialsExpansion::new(provider)));
    }

    if let Some(provider) = providers.tab {
        expansions.push(Arc::new(tab::TabExpansion::new(provider)));
    }

    expansions
        .into_iter()
        .filter(|expansion| {
            registry
                .register(Arc::clone(expansion), ExpansionType::Internal, ctx, config)
                .unwrap_or(false)
        })
        .count()
}

pub(crate) fn config_string(config: &PapiConfig, id: &str, key: &str, fallback: &str) -> String {
    config
        .expansion_value(id, key)
        .and_then(|value| value.as_str())
        .unwrap_or(fallback)
        .to_string()
}

pub(crate) fn config_i64(config: &PapiConfig, id: &str, key: &str, fallback: i64) -> i64 {
    config
        .expansion_value(id, key)
        .and_then(|value| value.as_integer())
        .unwrap_or(fallback)
}

/// Java `String.valueOf(double)` style: integral values keep one decimal.
pub(crate) fn java_double(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

pub(crate) fn java_float(value: f32) -> String {
    java_double(f64::from(value))
}

/// `#,###` integer grouping for already-rounded values.
pub(crate) fn group_i64(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::new();

    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }

    if value < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}

pub(crate) fn world_clock_24(ticks: i64) -> String {
    let total_minutes = ticks.rem_euclid(24_000) * 1_440 / 24_000 + 360;
    format!("{:02}:{:02}", (total_minutes / 60) % 24, total_minutes % 60)
}

pub(crate) fn world_clock_12(ticks: i64) -> String {
    let total_minutes = ticks.rem_euclid(24_000) * 1_440 / 24_000 + 360;
    let hour = (total_minutes / 60) % 24;
    let minute = total_minutes % 60;
    let suffix = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        value => value,
    };
    format!("{hour}:{minute:02} {suffix}")
}

/// Strip legacy `&`/`§` colour codes (Essentials' `nickname_stripped`).
pub(crate) fn strip_colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if (ch == '&' || ch == '§') && chars.peek().is_some() {
            chars.next();
        } else {
            out.push(ch);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::PlayerSnapshot;

    #[test]
    fn java_number_formatting() {
        assert_eq!(java_double(20.0), "20.0");
        assert_eq!(java_double(19.5), "19.5");
        assert_eq!(group_i64(1_234_567), "1,234,567");
        assert_eq!(group_i64(-1_200), "-1,200");
    }

    #[test]
    fn world_clocks_match_minecraft_day() {
        assert_eq!(world_clock_24(0), "06:00");
        assert_eq!(world_clock_24(6_000), "12:00");
        assert_eq!(world_clock_12(6_000), "12:00 PM");
        assert_eq!(world_clock_12(18_000), "12:00 AM");
    }

    #[test]
    fn colours_are_stripped() {
        assert_eq!(strip_colors("§aGreen &lBold"), "Green Bold");
    }

    #[test]
    fn builtins_register_all() {
        let registry = PapiRegistry::new();
        let mut config = PapiConfig::default();
        let plugins = BTreeSet::new();
        let ctx = RegistrationContext {
            enabled_plugins: &plugins,
            server_version: "1.21",
        };

        let count = register_builtins(
            &registry,
            &mut config,
            &ctx,
            BuiltinProviders {
                economy: None,
                permission: None,
                essentials: None,
                tab: None,
            },
        );

        assert_eq!(count, 2);
        assert!(registry.is_registered("player"));
        assert!(registry.is_registered("server"));
        assert!(!registry.is_registered("vault"));
    }

    #[test]
    fn builtins_skip_missing_providers() {
        struct PlayerlessTab;

        impl TabProvider for PlayerlessTab {
            fn expansion_value(&self, _player: &PlayerSnapshot, _key: &str) -> Option<String> {
                None
            }

            fn resolve_placeholder(
                &self,
                _viewer: &PlayerSnapshot,
                _target: Option<&PlayerSnapshot>,
                _placeholder: &str,
            ) -> String {
                String::new()
            }
        }

        let registry = PapiRegistry::new();
        let mut config = PapiConfig::default();
        let plugins = BTreeSet::new();
        let ctx = RegistrationContext {
            enabled_plugins: &plugins,
            server_version: "1.21",
        };

        let count = register_builtins(
            &registry,
            &mut config,
            &ctx,
            BuiltinProviders {
                tab: Some(Arc::new(PlayerlessTab)),
                ..BuiltinProviders::default()
            },
        );

        assert_eq!(count, 3);
        assert!(!registry.is_registered("essentials"));
        assert!(registry.is_registered("tab"));
    }
}
