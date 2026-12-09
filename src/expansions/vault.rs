//! `vault` expansion (`eco_*`, permission/chat placeholders).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::bridge::{EconomyProvider, PermissionProvider};
use crate::expansions::{config_string, group_i64};
use crate::{
    Expansion, PapiConfig, PlaceholderContext, PlayerRef, PlayerSnapshot, RegistrationContext,
};

pub struct VaultExpansion {
    economy: Option<Arc<dyn EconomyProvider>>,
    permission: Option<Arc<dyn PermissionProvider>>,
}

impl VaultExpansion {
    pub fn new(
        economy: Option<Arc<dyn EconomyProvider>>,
        permission: Option<Arc<dyn PermissionProvider>>,
    ) -> Self {
        Self {
            economy,
            permission,
        }
    }
}

impl Expansion for VaultExpansion {
    fn identifier(&self) -> &str {
        "vault"
    }

    fn author(&self) -> &str {
        "Sunrise"
    }

    fn version(&self) -> &str {
        "1.8.3"
    }

    fn required_plugin(&self) -> Option<&str> {
        Some("Vault")
    }

    fn can_register(&self, _context: &RegistrationContext<'_>) -> bool {
        self.economy.is_some() || self.permission.is_some()
    }

    fn defaults(&self) -> BTreeMap<String, toml::Value> {
        let mut defaults = BTreeMap::new();
        for (key, value) in [
            ("formatting.k", "k"),
            ("formatting.M", "M"),
            ("formatting.B", "B"),
            ("formatting.T", "T"),
            ("formatting.Q", "Q"),
        ] {
            defaults.insert(key.to_string(), toml::Value::String(value.to_string()));
        }
        defaults
    }

    fn on_request(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        if let Some(rest) = params.strip_prefix("eco_") {
            return self.economy(context, rest);
        }

        self.permission(context, params)
    }
}

impl VaultExpansion {
    fn economy(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        let player = context.player?;
        let economy = self.economy.as_ref()?;
        let balance = economy.balance(&player_ref(player));

        match params {
            "balance" => {
                let digits = economy.fractional_digits().max(2) as usize;
                Some(format!("{balance:.digits$}"))
            }
            "balance_fixed" => Some((balance.round() as i64).to_string()),
            "balance_commas" => Some(group_i64(balance.round() as i64)),
            "balance_formatted" => Some(suffix(balance, context.config, 3)),
            _ => params
                .strip_prefix("balance_")
                .and_then(|rest| rest.strip_suffix("dp"))
                .map(|digits| match digits.parse::<usize>() {
                    Ok(digits) => format!("{balance:.digits$}"),
                    Err(_) => format!("{digits} is not a valid number"),
                }),
        }
    }

    fn permission(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        let player = context.player?;
        let permission = self.permission.as_ref()?;
        let reference = player_ref(player);

        match params {
            "group" => permission
                .primary_group(&reference)
                .map(|group| group.to_lowercase()),
            "rank" => permission
                .primary_group(&reference)
                .map(|group| capitalize(&group)),
            "groups" => Some(permission.groups(&reference).join(", ")),
            "playerprefix" => Some(permission.player_prefix(&reference).unwrap_or_default()),
            "playersuffix" => Some(permission.player_suffix(&reference).unwrap_or_default()),
            _ => {
                if let Some(index) = params.strip_prefix("rankprefix_") {
                    return self.walk_groups(context, index, true);
                }
                if let Some(index) = params.strip_prefix("ranksuffix_") {
                    return self.walk_groups(context, index, false);
                }
                if let Some(group) = params.strip_prefix("groupprefix_") {
                    return Some(permission.group_prefix(group).unwrap_or_default());
                }
                if let Some(group) = params.strip_prefix("groupsuffix_") {
                    return Some(permission.group_suffix(group).unwrap_or_default());
                }
                if let Some(group) = params.strip_prefix("hasgroup_") {
                    let has = permission
                        .groups(&reference)
                        .iter()
                        .any(|entry| entry.eq_ignore_ascii_case(group));
                    return Some(context.boolean(has));
                }
                if let Some(group) = params.strip_prefix("inprimarygroup_") {
                    let primary = permission.primary_group(&reference);
                    let matches = primary.is_some_and(|entry| entry.eq_ignore_ascii_case(group));
                    return Some(context.boolean(matches));
                }
                if let Some(node) = params.strip_prefix("haspermission_") {
                    return Some(context.boolean(permission.has(&reference, node)));
                }
                None
            }
        }
    }
}

fn player_ref(player: &PlayerSnapshot) -> PlayerRef {
    PlayerRef::new(player.id, player.name.clone())
}

impl VaultExpansion {
    fn walk_groups(
        &self,
        context: &PlaceholderContext<'_>,
        index: &str,
        prefix: bool,
    ) -> Option<String> {
        let permission = self.permission.as_ref()?;
        let player = context.player?;
        let reference = player_ref(player);
        let parsed = index.parse::<usize>();

        let Ok(index) = parsed else {
            return Some(format!("Invalid number {index}"));
        };
        if index == 0 {
            return Some(format!("Invalid number {index}"));
        }

        for group in permission.groups(&reference).iter().skip(index - 1) {
            let value = if prefix {
                permission.group_prefix(group)
            } else {
                permission.group_suffix(group)
            };
            if value.as_deref().is_some_and(|text| !text.is_empty()) {
                return value;
            }
        }

        Some(String::new())
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn suffix(value: f64, config: &PapiConfig, digits: usize) -> String {
    const STEPS: [(&str, f64); 5] = [
        ("formatting.k", 1_000.0),
        ("formatting.M", 1_000_000.0),
        ("formatting.B", 1_000_000_000.0),
        ("formatting.T", 1_000_000_000_000.0),
        ("formatting.Q", 1_000_000_000_000_000.0),
    ];

    let mut chosen = None;
    for (key, step) in STEPS {
        if value.abs() >= step {
            chosen = Some((key, step));
        }
    }

    let Some((key, step)) = chosen else {
        return trim(value, digits);
    };

    let scaled = value / step;
    let suffix = config_string(config, "vault", key, key.trim_start_matches("formatting."));
    format!(
        "{}{}",
        trim(scaled, significant_digits(scaled, digits)),
        suffix
    )
}

fn significant_digits(value: f64, digits: usize) -> usize {
    let integer_digits = if value.abs() < 1.0 {
        1
    } else {
        value.abs().log10().floor() as usize + 1
    };
    digits.saturating_sub(integer_digits)
}

fn trim(value: f64, decimals: usize) -> String {
    let mut text = format!("{value:.decimals$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerSnapshot;

    struct Economy {
        balance: f64,
        digits: i32,
    }

    impl EconomyProvider for Economy {
        fn balance(&self, _player: &PlayerRef) -> f64 {
            self.balance
        }

        fn fractional_digits(&self) -> i32 {
            self.digits
        }
    }

    struct Permissions;

    impl PermissionProvider for Permissions {
        fn primary_group(&self, _player: &PlayerRef) -> Option<String> {
            Some("Admin".to_string())
        }

        fn groups(&self, _player: &PlayerRef) -> Vec<String> {
            vec!["Admin".to_string(), "Default".to_string()]
        }

        fn group_prefix(&self, group: &str) -> Option<String> {
            (group == "admin").then(|| "[Admin] ".to_string())
        }

        fn group_suffix(&self, _group: &str) -> Option<String> {
            Some(String::new())
        }

        fn player_prefix(&self, _player: &PlayerRef) -> Option<String> {
            Some("[P] ".to_string())
        }

        fn player_suffix(&self, _player: &PlayerRef) -> Option<String> {
            None
        }

        fn has(&self, _player: &PlayerRef, node: &str) -> bool {
            node == "essentials.fly"
        }
    }

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            id: 1,
            name: "Alex".to_string(),
            ..PlayerSnapshot::default()
        }
    }

    fn context<'a>(
        server: &'a ServerSnapshot,
        config: &'a PapiConfig,
        player: &'a PlayerSnapshot,
    ) -> PlaceholderContext<'a> {
        PlaceholderContext::new(server, config).with_player(Some(player))
    }

    #[test]
    fn vault_registers_with_either_provider() {
        let registry = crate::registry::PapiRegistry::new();
        let mut config = PapiConfig::default();
        let plugins = std::collections::BTreeSet::new();
        let registration = RegistrationContext {
            enabled_plugins: &plugins,
            server_version: "1.21",
        };

        let none = VaultExpansion::new(None, None);
        assert!(
            !registry
                .register(
                    Arc::new(none),
                    crate::ExpansionType::Internal,
                    &registration,
                    &mut config
                )
                .unwrap()
        );

        let economy = VaultExpansion::new(
            Some(Arc::new(Economy {
                balance: 1.0,
                digits: 2,
            })),
            None,
        );
        assert!(
            registry
                .register(
                    Arc::new(economy),
                    crate::ExpansionType::Internal,
                    &registration,
                    &mut config
                )
                .unwrap()
        );
    }

    #[test]
    fn vault_balance_default_decimals() {
        let expansion = VaultExpansion::new(
            Some(Arc::new(Economy {
                balance: 1234.5678,
                digits: 2,
            })),
            None,
        );
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "eco_balance"),
            Some("1234.57".into())
        );
    }

    #[test]
    fn vault_balance_dp() {
        let expansion = VaultExpansion::new(
            Some(Arc::new(Economy {
                balance: 1234.5678,
                digits: 2,
            })),
            None,
        );
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "eco_balance_3dp"),
            Some("1234.568".into())
        );
        assert_eq!(
            expansion.on_request(&context, "eco_balance_commas"),
            Some("1,235".into())
        );
    }

    #[test]
    fn vault_balance_invalid_dp() {
        let expansion = VaultExpansion::new(
            Some(Arc::new(Economy {
                balance: 1.0,
                digits: 2,
            })),
            None,
        );
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "eco_balance_xdp"),
            Some("x is not a valid number".into())
        );
    }

    #[test]
    fn vault_formatted_1200_is_1_2k() {
        let config = PapiConfig::default();
        assert_eq!(suffix(1200.0, &config, 3), "1.2k");
        assert_eq!(suffix(1000.0, &config, 3), "1k");
        assert_eq!(suffix(-1500.0, &config, 3), "-1.5k");
    }

    #[test]
    fn vault_formatted_1000_is_1k() {
        let config = PapiConfig::default();
        assert_eq!(suffix(1_000_000.0, &config, 3), "1M");
        assert_eq!(suffix(1_234_567.0, &config, 3), "1.23M");
    }

    #[test]
    fn vault_formatted_negative() {
        let config = PapiConfig::default();
        assert_eq!(suffix(-1_200_000.0, &config, 3), "-1.2M");
    }

    #[test]
    fn vault_min_long() {
        let config = PapiConfig::default();
        assert_eq!(suffix(i64::MIN as f64, &config, 3), "-9223Q");
    }

    #[test]
    fn vault_group_lowercase() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "group"),
            Some("admin".into())
        );
        assert_eq!(expansion.on_request(&context, "rank"), Some("Admin".into()));
        assert_eq!(
            expansion.on_request(&context, "hasgroup_admin"),
            Some("true".into())
        );
    }

    #[test]
    fn vault_rank_capitalized() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(expansion.on_request(&context, "rank"), Some("Admin".into()));
        assert_eq!(
            expansion.on_request(&context, "inprimarygroup_Admin"),
            Some("true".into())
        );
    }

    #[test]
    fn vault_hasgroup() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "hasgroup_default"),
            Some("true".into())
        );
        assert_eq!(
            expansion.on_request(&context, "hasgroup_other"),
            Some("false".into())
        );
    }

    #[test]
    fn vault_rank_prefix_walks_groups() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "groupprefix_admin"),
            Some("[Admin] ".into())
        );
        assert_eq!(
            expansion.on_request(&context, "playerprefix"),
            Some("[P] ".into())
        );
    }

    #[test]
    fn vault_invalid_index_message() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "rankprefix_x"),
            Some("Invalid number x".into())
        );
    }

    #[test]
    fn vault_haspermission() {
        let expansion = VaultExpansion::new(None, Some(Arc::new(Permissions)));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = context(&server, &config, &player);
        assert_eq!(
            expansion.on_request(&context, "haspermission_essentials.fly"),
            Some("true".into())
        );
        assert_eq!(
            expansion.on_request(&context, "haspermission_other"),
            Some("false".into())
        );
    }
}
