//! Bridge contracts for features that live outside this crate.
//!
//! Upstream PlaceholderAPI reaches into Bukkit and into the `Vault`, `TAB` and `Essentials`
//! plugins. Sunrise already ships first-party equivalents (`sunrise-vault`, `sunrise-tab`,
//! `sunrise-essentials`), so the port keeps the *placeholder surface* and pushes the data access
//! behind these traits. Adapters are a separate, thin concern (see `MASTERPLAN.md`, Wave 4).
//!
//! All traits are object-safe and thread-safe; expansions hold `Arc<dyn ...>`.

use std::sync::Arc;

use crate::{PlayerRef, PlayerSnapshot, Position};

/// `Vault` economy (`net.milkbowl.vault.economy.Economy`).
pub trait EconomyProvider: Send + Sync {
    fn balance(&self, player: &PlayerRef) -> f64;

    /// Upstream `Economy#fractionalDigits`; Vault's default is 2.
    fn fractional_digits(&self) -> i32 {
        2
    }

    /// Descending balance snapshot for `%vault_baltop_<n>%`.
    fn baltop(&self, offset: usize, limit: usize) -> Vec<(PlayerRef, f64)> {
        let _ = (offset, limit);
        Vec::new()
    }
}

/// `Vault` permissions + chat (`Permission` / `Chat`).
pub trait PermissionProvider: Send + Sync {
    fn primary_group(&self, player: &PlayerRef) -> Option<String>;

    fn groups(&self, player: &PlayerRef) -> Vec<String> {
        let _ = player;
        Vec::new()
    }

    fn group_prefix(&self, group: &str) -> Option<String>;

    fn group_suffix(&self, group: &str) -> Option<String>;

    fn player_prefix(&self, player: &PlayerRef) -> Option<String>;

    fn player_suffix(&self, player: &PlayerRef) -> Option<String>;

    fn has(&self, player: &PlayerRef, node: &str) -> bool;
}

/// Adapter exposing any `sunrise_plugin_sdk::permission::PermissionProvider` to `sunrise-papi`.
pub struct SdkPermissionProvider<P>(pub P);

impl<P: sunrise_plugin_sdk::permission::PermissionProvider> PermissionProvider
    for SdkPermissionProvider<P>
{
    fn primary_group(&self, _player: &PlayerRef) -> Option<String> {
        None
    }

    fn group_prefix(&self, _group: &str) -> Option<String> {
        None
    }

    fn group_suffix(&self, _group: &str) -> Option<String> {
        None
    }

    fn player_prefix(&self, _player: &PlayerRef) -> Option<String> {
        None
    }

    fn player_suffix(&self, _player: &PlayerRef) -> Option<String> {
        None
    }

    fn has(&self, player: &PlayerRef, node: &str) -> bool {
        self.0
            .has_permission(crate::to_sdk_player_id(player.id), node)
    }
}

/// A named Essentials home.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeEntry {
    pub name: String,
    pub position: Position,
}

/// Kit availability for `%essentials_kit_*%` and `%essentials_is_available_<kit>%`.
#[derive(Debug, Clone, PartialEq)]
pub struct KitStatus {
    pub name: String,
    pub available: bool,
    pub last_used: Option<i64>,
    /// Remaining cooldown in seconds, when the kit is on cooldown.
    pub cooldown_secs: Option<i64>,
}

/// `EssentialsX` (`com.earth2me.essentials.Essentials` + `User`).
pub trait EssentialsProvider: Send + Sync {
    fn balance(&self, player: &PlayerRef) -> f64;

    fn baltop(&self, offset: usize, limit: usize) -> Vec<(PlayerRef, f64)>;

    fn nickname(&self, player: &PlayerRef) -> Option<String>;

    /// `%essentials_rank%` — capitalized primary group (Essentials falls back to `default`).
    fn rank(&self, player: &PlayerRef) -> Option<String>;

    fn afk(&self, player: &PlayerRef) -> bool;

    fn afk_reason(&self, player: &PlayerRef) -> Option<String>;

    fn vanished(&self, player: &PlayerRef) -> bool;

    fn god_mode(&self, player: &PlayerRef) -> bool;

    fn muted(&self, player: &PlayerRef) -> bool;

    fn muted_remaining_secs(&self, player: &PlayerRef) -> Option<i64>;

    fn home(&self, player: &PlayerRef, name: &str) -> Option<HomeEntry>;

    fn homes(&self, player: &PlayerRef) -> Vec<HomeEntry> {
        let _ = player;
        Vec::new()
    }

    fn kit(&self, player: &PlayerRef, name: &str) -> Option<KitStatus>;

    fn worth(&self, player: &PlayerRef) -> Option<f64>;

    fn jailed(&self, player: &PlayerRef) -> bool;

    fn jail_remaining_secs(&self, player: &PlayerRef) -> Option<i64>;

    fn tp_cooldown_secs(&self, player: &PlayerRef) -> Option<i64>;

    fn msg_ignore(&self, player: &PlayerRef) -> bool;

    fn pm_recipient(&self, player: &PlayerRef) -> Option<String>;
}

/// `TAB`'s own placeholder expansion (identifier `tab`, `persist = true`).
pub trait TabProvider: Send + Sync {
    /// `tabprefix`, `tabsuffix`, `tagprefix`, `tagsuffix`, `customtabname`, `scoreboard_name`, ...
    /// `raw` variants are handled by the expansion itself.
    fn expansion_value(&self, player: &PlayerSnapshot, key: &str) -> Option<String>;

    /// TAB's placeholder engine for `%tab_placeholder_<placeholder>%` and `%tab_replace_<%x>%`.
    fn resolve_placeholder(
        &self,
        viewer: &PlayerSnapshot,
        target: Option<&PlayerSnapshot>,
        placeholder: &str,
    ) -> String;
}

/// Adapter exposing a registered `sunrise-plugin-sdk` economy service to PAPI expansions.
pub struct SdkEconomyProvider(pub Arc<dyn sunrise_plugin_sdk::world_services::EconomyProvider>);

impl EconomyProvider for SdkEconomyProvider {
    fn balance(&self, player: &PlayerRef) -> f64 {
        self.0.balance(crate::to_sdk_player_id(player.id))
    }

    fn fractional_digits(&self) -> i32 {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunrise_plugin_sdk::permission::{MapPermissionProvider, Tristate};

    #[test]
    fn sdk_permission_provider_bridges_checks_and_player_ref() {
        let player = PlayerRef::new(42, "Alex");
        let sdk_ref: sunrise_plugin_sdk::identity::PlayerRef = player.clone().into();
        assert_eq!(PlayerRef::from(sdk_ref), player);

        let mut map = MapPermissionProvider::new();
        map.set(
            crate::to_sdk_player_id(player.id),
            "papi.admin",
            Tristate::True,
        );
        let bridge = SdkPermissionProvider(map);

        assert!(bridge.has(&player, "papi.admin"));
        assert!(!bridge.has(&player, "papi.other"));
        assert_eq!(bridge.primary_group(&player), None);
    }
}
