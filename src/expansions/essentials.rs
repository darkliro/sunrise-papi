//! `essentials` expansion.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::bridge::{EssentialsProvider, HomeEntry};
use crate::expansions::{
    config_string, group_i64, java_double, strip_colors, world_clock_12, world_clock_24,
};
use crate::timefmt::format_unix;
use crate::{
    Expansion, PapiConfig, PlaceholderContext, PlayerRef, PlayerSnapshot, RegistrationContext,
};

pub struct EssentialsExpansion {
    provider: Arc<dyn EssentialsProvider>,
}

impl EssentialsExpansion {
    pub fn new(provider: Arc<dyn EssentialsProvider>) -> Self {
        Self { provider }
    }
}

impl Expansion for EssentialsExpansion {
    fn identifier(&self) -> &str {
        "essentials"
    }

    fn author(&self) -> &str {
        "Sunrise"
    }

    fn version(&self) -> &str {
        "2.0.0"
    }

    fn required_plugin(&self) -> Option<&str> {
        Some("Essentials")
    }

    fn can_register(&self, _context: &RegistrationContext<'_>) -> bool {
        true
    }

    fn defaults(&self) -> BTreeMap<String, toml::Value> {
        let mut defaults = BTreeMap::new();
        for (key, value) in [
            ("formatting.k", "k"),
            ("formatting.m", "m"),
            ("formatting.b", "b"),
            ("formatting.t", "t"),
            ("formatting.q", "q"),
            ("baltop.refresh", "5s"),
        ] {
            defaults.insert(key.to_string(), toml::Value::String(value.to_string()));
        }
        defaults
    }

    fn on_request(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        let (params, raw) = match params.strip_prefix("raw_") {
            Some(rest) => (rest, true),
            None => (params, false),
        };

        if let Some(rest) = params.strip_prefix("baltop_") {
            return self.baltop(context, rest);
        }

        let player = context.player?;
        let reference = player_ref(player);

        match params {
            "afk" => Some(context.boolean(self.provider.afk(&reference))),
            "afk_reason" => Some(translate_colors(
                &self.provider.afk_reason(&reference).unwrap_or_default(),
            )),
            "vanished" => Some(context.boolean(self.provider.vanished(&reference))),
            "godmode" => Some(context.boolean(self.provider.god_mode(&reference))),
            "fly" => Some(context.boolean(player.allow_flight)),
            "muted" | "is_muted" => Some(context.boolean(self.provider.muted(&reference))),
            "muted_time_remaining" => Some(
                self.provider
                    .muted_remaining_secs(&reference)
                    .unwrap_or(0)
                    .to_string(),
            ),
            "msg_ignore" => Some(context.boolean(self.provider.msg_ignore(&reference))),
            "pm_recipient" => Some(self.provider.pm_recipient(&reference).unwrap_or_default()),
            "nickname" => Some(self.provider.nickname(&reference).unwrap_or_default()),
            "nickname_stripped" => Some(strip_colors(
                &self.provider.nickname(&reference).unwrap_or_default(),
            )),
            "safe_online" => {
                Some(context.boolean(player.online && !self.provider.vanished(&reference)))
            }
            "tp_cooldown" => Some(
                self.provider
                    .tp_cooldown_secs(&reference)
                    .unwrap_or(0)
                    .to_string(),
            ),
            "jailed" => Some(context.boolean(self.provider.jailed(&reference))),
            "jailed_time_remaining" => Some(
                self.provider
                    .jail_remaining_secs(&reference)
                    .unwrap_or(0)
                    .to_string(),
            ),
            "worth" => self.provider.worth(&reference).map(java_double),
            "world_date" => Some(
                format_unix("MMM d, yyyy", context.now_unix)
                    .unwrap_or_else(|_| "invalid date format".to_string()),
            ),
            "world_time" => Some(world_clock_12(player.world_time)),
            "world_time_24" => Some(world_clock_24(player.world_time)),
            "home_total" => Some(self.provider.homes(&reference).len().to_string()),
            _ => self.family(context, player, &reference, params, raw),
        }
    }
}

impl EssentialsExpansion {
    fn baltop(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        let player = context.player?;

        if params == "rank" {
            let board = self.provider.baltop(0, 1_000);
            let rank = board
                .iter()
                .position(|(entry, _)| entry.id == player.id)
                .map(|index| index + 1);
            return Some(rank.map(|rank| rank.to_string()).unwrap_or_default());
        }

        let variants = [
            "balance_fixed_",
            "balance_commas_",
            "balance_formatted_",
            "balance_",
            "player_stripped_",
            "player_",
        ];
        let (variant, rank) = variants
            .iter()
            .find_map(|variant| params.strip_prefix(variant).map(|rank| (*variant, rank)))?;

        let Ok(rank) = rank.parse::<usize>() else {
            return Some("Invalid rank".to_string());
        };
        let Some(limit) = rank.checked_add(1) else {
            return Some("0".to_string());
        };
        let board = self.provider.baltop(0, limit);
        let Some((entry, balance)) = board.get(rank) else {
            return Some("0".to_string());
        };

        let value = match variant {
            "balance_fixed_" => (balance.round() as i64).to_string(),
            "balance_commas_" => group_i64(balance.round() as i64),
            "balance_formatted_" => suffix_essentials(*balance, context.config),
            "balance_" => format!("{balance:.2}"),
            "player_stripped_" => strip_colors(&entry.name),
            _ => entry.name.clone(),
        };
        Some(value)
    }

    fn family(
        &self,
        context: &PlaceholderContext<'_>,
        player: &PlayerSnapshot,
        reference: &PlayerRef,
        params: &str,
        raw: bool,
    ) -> Option<String> {
        if let Some(name) = params.strip_prefix("home_has_") {
            let exists = self.provider.home(reference, name).is_some();
            return Some(context.boolean(exists));
        }

        if let Some(index) = params.strip_prefix("home_name_") {
            return Some(home_name(self.provider.homes(reference).as_slice(), index));
        }

        if let Some(rest) = params.strip_prefix("home_") {
            return home_field(self.provider.as_ref(), reference, rest);
        }

        if let Some(name) = params.strip_prefix("kit_last_use_") {
            let kit = self.provider.kit(reference, name);
            let value = kit.and_then(|kit| kit.last_used).unwrap_or(0);
            return Some(if raw {
                (value * 1_000).to_string()
            } else {
                value.to_string()
            });
        }

        if let Some(name) = params.strip_prefix("kit_is_available_") {
            let available = self
                .provider
                .kit(reference, name)
                .is_some_and(|kit| kit.available);
            return Some(context.boolean(available));
        }

        if let Some(name) = params.strip_prefix("kit_time_until_available_") {
            let remaining = self
                .provider
                .kit(reference, name)
                .and_then(|kit| kit.cooldown_secs)
                .unwrap_or(0);
            return Some(if raw {
                (remaining * 1_000).to_string()
            } else {
                remaining.to_string()
            });
        }

        if let Some(name) = params.strip_prefix("kit_has_") {
            let node = format!("essentials.kits.{name}");
            let allowed = player
                .permissions
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(&node));
            return Some(context.boolean(allowed));
        }

        if params.starts_with("kit_") {
            return Some("Invalid kit name".to_string());
        }

        None
    }
}

fn player_ref(player: &PlayerSnapshot) -> PlayerRef {
    PlayerRef::new(player.id, player.name.clone())
}

fn home_name(homes: &[HomeEntry], index: &str) -> String {
    let Ok(index) = index.parse::<usize>() else {
        return "Invalid home".to_string();
    };
    homes
        .get(index)
        .map(|home| home.name.clone())
        .unwrap_or_else(|| "Invalid home".to_string())
}

fn home_field(
    provider: &dyn EssentialsProvider,
    reference: &PlayerRef,
    rest: &str,
) -> Option<String> {
    let (key, field) = rest.rsplit_once('_')?;
    let home = match key.parse::<usize>() {
        Ok(index) => provider.homes(reference).get(index).cloned(),
        Err(_) => provider.home(reference, key),
    };

    let Some(home) = home else {
        return Some("Invalid home".to_string());
    };

    let value = match field {
        "w" | "world" => home.position.world.clone(),
        "x" => group_i64(home.position.x.round() as i64),
        "y" => group_i64(home.position.y.round() as i64),
        "z" => group_i64(home.position.z.round() as i64),
        _ => return None,
    };
    Some(value)
}

fn suffix_essentials(value: f64, config: &PapiConfig) -> String {
    const STEPS: [(&str, f64); 5] = [
        ("formatting.k", 1_000.0),
        ("formatting.m", 1_000_000.0),
        ("formatting.b", 1_000_000_000.0),
        ("formatting.t", 1_000_000_000_000.0),
        ("formatting.q", 1_000_000_000_000_000.0),
    ];

    let mut chosen = None;
    for (key, step) in STEPS {
        if value.abs() >= step {
            chosen = Some((key, step));
        }
    }

    let Some((key, step)) = chosen else {
        return format!("{value:.2}");
    };
    let scaled = value / step;
    let text = format!("{scaled:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!(
        "{text}{}",
        config_string(
            config,
            "essentials",
            key,
            key.trim_start_matches("formatting.")
        )
    )
}

fn translate_colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '&' && chars.peek().is_some() {
            out.push('§');
            out.push(chars.next().unwrap_or('&'));
        } else {
            out.push(ch);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::KitStatus;
    use crate::{Position, ServerSnapshot};

    struct Provider;

    impl EssentialsProvider for Provider {
        fn balance(&self, _player: &PlayerRef) -> f64 {
            0.0
        }

        fn baltop(&self, offset: usize, limit: usize) -> Vec<(PlayerRef, f64)> {
            let board = vec![
                (PlayerRef::new(1, "Alex".to_string()), 5_000.0),
                (PlayerRef::new(2, "§aBob".to_string()), 1_200.0),
            ];
            board.into_iter().skip(offset).take(limit).collect()
        }

        fn nickname(&self, _player: &PlayerRef) -> Option<String> {
            Some("§aAlex".to_string())
        }

        fn rank(&self, _player: &PlayerRef) -> Option<String> {
            Some("Admin".to_string())
        }

        fn afk(&self, _player: &PlayerRef) -> bool {
            true
        }

        fn afk_reason(&self, _player: &PlayerRef) -> Option<String> {
            Some("&7brb".to_string())
        }

        fn vanished(&self, _player: &PlayerRef) -> bool {
            false
        }

        fn god_mode(&self, _player: &PlayerRef) -> bool {
            true
        }

        fn muted(&self, _player: &PlayerRef) -> bool {
            true
        }

        fn muted_remaining_secs(&self, _player: &PlayerRef) -> Option<i64> {
            Some(30)
        }

        fn home(&self, _player: &PlayerRef, name: &str) -> Option<HomeEntry> {
            (name == "base").then(|| HomeEntry {
                name: "base".to_string(),
                position: Position {
                    world: "world".to_string(),
                    x: 1_234.5,
                    y: 64.0,
                    z: -2_000.4,
                    ..Position::default()
                },
            })
        }

        fn homes(&self, _player: &PlayerRef) -> Vec<HomeEntry> {
            self.home(_player, "base").into_iter().collect()
        }

        fn kit(&self, _player: &PlayerRef, name: &str) -> Option<KitStatus> {
            (name == "starter").then(|| KitStatus {
                name: "starter".to_string(),
                available: true,
                last_used: Some(1_700_000_000),
                cooldown_secs: Some(60),
            })
        }

        fn worth(&self, _player: &PlayerRef) -> Option<f64> {
            Some(12.5)
        }

        fn jailed(&self, _player: &PlayerRef) -> bool {
            false
        }

        fn jail_remaining_secs(&self, _player: &PlayerRef) -> Option<i64> {
            Some(0)
        }

        fn tp_cooldown_secs(&self, _player: &PlayerRef) -> Option<i64> {
            Some(5)
        }

        fn msg_ignore(&self, _player: &PlayerRef) -> bool {
            false
        }

        fn pm_recipient(&self, _player: &PlayerRef) -> Option<String> {
            Some("Bob".to_string())
        }
    }

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            id: 1,
            name: "Alex".to_string(),
            online: true,
            world_time: 6_000,
            allow_flight: true,
            permissions: std::collections::BTreeSet::from(["essentials.kits.starter".to_string()]),
            ..PlayerSnapshot::default()
        }
    }

    fn run(params: &str) -> Option<String> {
        let expansion = EssentialsExpansion::new(Arc::new(Provider));
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player();
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        expansion.on_request(&context, params)
    }

    #[test]
    fn essentials_baltop_zero_based() {
        assert_eq!(run("baltop_balance_0"), Some("5000.00".into()));
        assert_eq!(run("baltop_balance_1"), Some("1200.00".into()));
        assert_eq!(run("baltop_player_1"), Some("§aBob".into()));
        assert_eq!(run("baltop_player_stripped_1"), Some("Bob".into()));
    }

    #[test]
    fn essentials_baltop_out_of_range() {
        assert_eq!(run("baltop_balance_9"), Some("0".into()));
        assert_eq!(run("baltop_balance_x"), Some("Invalid rank".into()));
    }

    #[test]
    fn essentials_baltop_rank() {
        assert_eq!(run("baltop_rank"), Some("1".into()));
    }

    #[test]
    fn essentials_afk_reason_color() {
        assert_eq!(run("afk_reason"), Some("§7brb".into()));
    }

    #[test]
    fn essentials_flags_boolean_strings() {
        assert_eq!(run("afk"), Some("true".into()));
        assert_eq!(run("godmode"), Some("true".into()));
        assert_eq!(run("safe_online"), Some("true".into()));
        assert_eq!(run("fly"), Some("true".into()));
    }

    #[test]
    fn essentials_home_coords_format() {
        assert_eq!(run("home_base_x"), Some("1,235".into()));
        assert_eq!(run("home_base_y"), Some("64".into()));
        assert_eq!(run("home_base_z"), Some("-2,000".into()));
        assert_eq!(run("home_name_0"), Some("base".into()));
    }

    #[test]
    fn essentials_home_invalid() {
        assert_eq!(run("home_missing_x"), Some("Invalid home".into()));
        assert_eq!(run("home_9_x"), Some("Invalid home".into()));
        assert_eq!(run("home_name_9"), Some("Invalid home".into()));
    }

    #[test]
    fn essentials_kit_available() {
        assert_eq!(run("kit_is_available_starter"), Some("true".into()));
        assert_eq!(run("kit_time_until_available_starter"), Some("60".into()));
        assert_eq!(
            run("raw_kit_time_until_available_starter"),
            Some("60000".into())
        );
        assert_eq!(run("kit_has_starter"), Some("true".into()));
    }

    #[test]
    fn essentials_kit_invalid() {
        assert_eq!(run("kit_is_available_missing"), Some("false".into()));
        assert_eq!(run("kit_bogus"), Some("Invalid kit name".into()));
    }

    #[test]
    fn essentials_world_time() {
        assert_eq!(run("world_time_24"), Some("12:00".into()));
        assert_eq!(run("world_time"), Some("12:00 PM".into()));
    }

    #[test]
    fn essentials_worth_missing() {
        assert_eq!(run("worth"), Some("12.5".into()));
        assert_eq!(run("worth_stone"), None);
    }

    #[test]
    fn essentials_tp_cooldown() {
        assert_eq!(run("tp_cooldown"), Some("5".into()));
        assert_eq!(run("jailed"), Some("false".into()));
    }
}
