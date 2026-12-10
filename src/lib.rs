//! `sunrise-papi`: first-party, transport-agnostic PlaceholderAPI parity for Sunrise servers.
//!
//! The upstream oracle is `PlaceholderAPI/PlaceholderAPI` 2.12.4-DEV. This crate keeps the
//! observable contract of that plugin (percent and bracket closures, relational placeholders,
//! case-insensitive identifiers, expansion lifecycle) while dropping every Bukkit, JVM and
//! eCloud-only mechanism.
//!
//! This file is the **Wave 0 seam**: it owns the shared vocabulary only. Implementation slices
//! own their module files; they must not edit this file. See `MASTERPLAN.md`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod bridge;
pub mod config;
pub mod engine;
pub mod expansions;
pub mod parser;
pub mod registry;
pub mod sdk_plugin;
pub mod timefmt;

pub use sdk_plugin::PapiPlugin;

/// Unique player identifier (128-bit UUID, same convention as `sunrise-tab` and `sunrise-essentials`).
pub type PlayerId = u128;

/// Stable player identity used by registries, providers and expansion lookups.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlayerRef {
    pub id: PlayerId,
    pub name: String,
}

pub const fn to_sdk_player_id(id: PlayerId) -> sunrise_plugin_sdk::identity::PlayerId {
    sunrise_plugin_sdk::identity::PlayerId::new(id)
}

pub const fn from_sdk_player_id(id: sunrise_plugin_sdk::identity::PlayerId) -> PlayerId {
    id.as_u128()
}

impl PlayerRef {
    pub fn new(id: PlayerId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
        }
    }
}

impl From<sunrise_plugin_sdk::identity::PlayerRef> for PlayerRef {
    fn from(value: sunrise_plugin_sdk::identity::PlayerRef) -> Self {
        Self {
            id: value.id.as_u128(),
            name: value.name,
        }
    }
}

impl From<PlayerRef> for sunrise_plugin_sdk::identity::PlayerRef {
    fn from(value: PlayerRef) -> Self {
        Self::new(
            sunrise_plugin_sdk::identity::PlayerId::new(value.id),
            value.name,
        )
    }
}

/// Where an expansion came from. Mirrors the upstream `PlaceholderExpansion.Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExpansionType {
    /// Registered by first-party code (a bundled plugin in upstream terms).
    #[default]
    Internal,
    /// Loaded from the expansions directory (upstream) or a third-party Sunrise mod.
    External,
}

/// Placeholder delimiters. Upstream calls these `Replacer.Closure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Closure {
    /// `%identifier_params%`
    Percent,
    /// `{identifier_params}`
    Bracket,
}

impl Closure {
    pub const fn head(self) -> char {
        match self {
            Self::Percent => '%',
            Self::Bracket => '{',
        }
    }

    pub const fn tail(self) -> char {
        match self {
            Self::Percent => '%',
            Self::Bracket => '}',
        }
    }
}

/// A world position, optionally bound to the dimension it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub world: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            world: String::new(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

/// Item stack projection needed by `%player_item_in_hand*%`-style placeholders.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ItemSnapshot {
    /// Registry-style material key, e.g. `minecraft:diamond_sword`.
    pub material: String,
    /// Rendered display name (may contain legacy formatting).
    pub display_name: String,
    pub amount: i32,
    pub durability: i16,
    pub max_durability: i16,
    pub custom_model_data: i32,
    pub enchantments: BTreeMap<String, i32>,
}

/// One player's full placeholder-facing projection. Providers fill this from live server state;
/// every expansion reads only from it so the engine stays testable without a server.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub id: PlayerId,
    pub name: String,
    pub display_name: String,
    /// Canonical `xxxxxxxx-xxxx-...` form of `id`.
    pub uuid: String,
    pub online: bool,
    pub has_played_before: bool,
    pub whitelisted: bool,
    pub banned: bool,
    pub op: bool,
    pub first_played: i64,
    pub last_played: i64,

    pub server: String,
    pub world: String,
    pub world_type: String,
    pub position: Position,
    pub biome: String,
    pub light_level: u8,
    pub compass_target: Option<Position>,
    pub bed_spawn: Option<Position>,

    pub gamemode: String,
    pub health: f64,
    pub max_health: f64,
    pub absorption: f64,
    pub food_level: i32,
    pub saturation: f64,
    pub air: i32,
    pub max_air: i32,
    pub remaining_air: i32,
    pub level: i32,
    /// Progress towards the next level, `0.0..=1.0` (upstream `Player#getExp`).
    pub exp: f64,
    pub total_exp: i64,
    pub ping_ms: i32,
    pub fly_speed: f32,
    pub walk_speed: f32,
    pub last_damage: f64,
    pub no_damage_ticks: i32,
    pub ticks_lived: i64,
    pub sleep_ticks: i32,
    pub time_offset: i64,
    pub world_time: i64,
    pub weather_duration: i32,
    pub thunder_duration: i32,

    pub allow_flight: bool,
    pub can_pickup_items: bool,
    pub is_flying: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub sleeping: bool,
    pub dead: bool,
    pub leashed: bool,
    pub inside_vehicle: bool,
    pub conversing: bool,

    pub item_in_hand: Option<ItemSnapshot>,
    pub item_in_offhand: Option<ItemSnapshot>,
    /// Helmet, chestplate, leggings, boots.
    pub armor: [Option<ItemSnapshot>; 4],
    pub empty_slots: i32,
    pub total_slots: i32,

    pub locale: String,
    pub permissions: BTreeSet<String>,
    pub groups: Vec<String>,
    pub primary_group: String,
}

/// Server-wide projection consumed by the `server` expansion and by `PlaceholderContext`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ServerSnapshot {
    pub name: String,
    /// `paper`, `folia`, `sunrise`, ...
    pub variant: String,
    pub version: String,
    pub build: String,
    pub online: usize,
    pub max_players: usize,
    pub unique_joins: i64,
    pub has_whitelist: bool,
    /// 1, 5 and 15 minute TPS samples, newest last (upstream `Bukkit.getTPS()`).
    pub tps: [f64; 3],
    pub uptime_secs: i64,
    pub ram_used_mb: i64,
    pub ram_free_mb: i64,
    pub ram_total_mb: i64,
    pub ram_max_mb: i64,
    pub total_chunks: usize,
    pub total_entities: usize,
    pub total_living_entities: usize,
}

/// Effective PlaceholderAPI-style configuration. `config.rs` owns parsing and validation; this
/// type is the seam the engine and expansions read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PapiConfig {
    pub check_updates: bool,
    pub cloud_enabled: bool,
    pub cloud_sorting: String,
    /// Rendered for `true` (upstream `boolean.true`, default `"true"`; shipped file uses `"yes"`).
    pub boolean_true: String,
    /// Rendered for `false` (upstream `boolean.false`, default `"false"`; shipped file uses `"no"`).
    pub boolean_false: String,
    pub date_format: String,
    pub detect_malicious_expansions: bool,
    pub use_adventure_provided_replacer: bool,
    pub debug: bool,
    /// Per-expansion defaults keyed by expansion identifier (upstream `expansions.<id>.*`).
    pub expansions: BTreeMap<String, BTreeMap<String, toml::Value>>,
}

impl Default for PapiConfig {
    fn default() -> Self {
        Self {
            check_updates: true,
            cloud_enabled: true,
            cloud_sorting: "name".to_string(),
            boolean_true: "true".to_string(),
            boolean_false: "false".to_string(),
            date_format: "MM/dd/yy HH:mm:ss".to_string(),
            detect_malicious_expansions: true,
            use_adventure_provided_replacer: false,
            debug: false,
            expansions: BTreeMap::new(),
        }
    }
}

impl PapiConfig {
    /// Upstream `PlaceholderAPIPlugin.booleanTrue()`.
    pub fn boolean_true(&self) -> &str {
        &self.boolean_true
    }

    /// Upstream `PlaceholderAPIPlugin.booleanFalse()`.
    pub fn boolean_false(&self) -> &str {
        &self.boolean_false
    }

    pub fn boolean(&self, value: bool) -> String {
        if value {
            self.boolean_true.clone()
        } else {
            self.boolean_false.clone()
        }
    }

    /// Per-expansion config value lookup (`expansions.<identifier>.<key>`).
    pub fn expansion_value(&self, identifier: &str, key: &str) -> Option<&toml::Value> {
        self.expansions
            .get(&identifier.to_ascii_lowercase())
            .and_then(|section| section.get(key))
    }
}

/// Resolution context handed to every expansion request.
pub struct PlaceholderContext<'a> {
    pub player: Option<&'a PlayerSnapshot>,
    pub server: &'a ServerSnapshot,
    pub config: &'a PapiConfig,
    /// Seconds since the Unix epoch; injected so expansions stay deterministic in tests.
    pub now_unix: i64,
    /// Engine handle for nested resolution (e.g. `%tab_replace_<x>%`). `None` in unit tests that
    /// do not exercise nesting; expansions must degrade to their own literal text in that case.
    pub nested: Option<&'a dyn NestedResolver>,
}

impl<'a> PlaceholderContext<'a> {
    pub fn new(server: &'a ServerSnapshot, config: &'a PapiConfig) -> Self {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0);

        Self {
            player: None,
            server,
            config,
            now_unix,
            nested: None,
        }
    }

    pub fn with_player(mut self, player: Option<&'a PlayerSnapshot>) -> Self {
        self.player = player;
        self
    }

    pub fn with_nested(mut self, nested: &'a dyn NestedResolver) -> Self {
        self.nested = Some(nested);
        self
    }

    /// Re-run placeholder resolution over expansion-produced text (upstream callers do this
    /// themselves; the engine version adds a nesting budget).
    pub fn resolve_nested(&self, text: &str) -> String {
        match self.nested {
            Some(resolver) => resolver.resolve_text(self.player, text),
            None => text.to_string(),
        }
    }

    pub fn boolean(&self, value: bool) -> String {
        self.config.boolean(value)
    }
}

/// Non-cyclic handle used by expansions that need re-entrant resolution.
pub trait NestedResolver: Send + Sync {
    fn resolve_text(&self, player: Option<&PlayerSnapshot>, text: &str) -> String;
}

/// Registration gate inputs (upstream `canRegister` + Bukkit plugin lookup).
#[derive(Debug, Clone)]
pub struct RegistrationContext<'a> {
    pub enabled_plugins: &'a BTreeSet<String>,
    pub server_version: &'a str,
}

/// The PlaceholderAPI `PlaceholderExpansion` contract, flattened into one object-safe trait.
///
/// Returning `None` from [`Expansion::on_request`] means "not handled": the caller restores the
/// literal placeholder. Returning `Some("")` means "handled, empty value". Upstream draws the same
/// distinction between `null` and `""` (`CharsReplacer.java:127-136`).
pub trait Expansion: Send + Sync {
    fn identifier(&self) -> &str;

    fn author(&self) -> &str;

    fn version(&self) -> &str;

    fn name(&self) -> &str {
        self.identifier()
    }

    fn placeholders(&self) -> &[String] {
        &[]
    }

    fn required_plugin(&self) -> Option<&str> {
        None
    }

    fn persist(&self) -> bool {
        false
    }

    /// Defaults mirrored into `expansions.<identifier>.*` on registration (`Configurable`).
    fn defaults(&self) -> BTreeMap<String, toml::Value> {
        BTreeMap::new()
    }

    fn can_register(&self, context: &RegistrationContext<'_>) -> bool {
        match self.required_plugin() {
            Some(plugin) => context
                .enabled_plugins
                .iter()
                .any(|enabled| enabled.eq_ignore_ascii_case(plugin)),
            None => true,
        }
    }

    fn on_request(&self, _context: &PlaceholderContext<'_>, _params: &str) -> Option<String> {
        None
    }

    /// Upstream `Relational#onPlaceholderRequest(one, two, params)`.
    fn on_relational(
        &self,
        _one: &PlayerSnapshot,
        _two: &PlayerSnapshot,
        _params: &str,
    ) -> Option<String> {
        None
    }

    /// Upstream `Taskable#start`.
    fn start(&self) {}

    /// Upstream `Taskable#stop`.
    fn stop(&self) {}

    /// Upstream `Cacheable#clear`.
    fn clear(&self) {}

    /// Upstream `Cleanable#cleanup(Player)` on quit.
    fn cleanup(&self, _player: &PlayerRef) {}
}

/// Crate-wide error type.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PapiError {
    #[error("invalid expansion identifier: {0}")]
    InvalidIdentifier(String),
    #[error("expansion identifier already in use: {0}")]
    DuplicateIdentifier(String),
    #[error("expansion not registered: {0}")]
    NotRegistered(String),
    #[error("invalid placeholder config: {0}")]
    Config(String),
    #[error("placeholder nesting exceeded the depth budget at: {0}")]
    NestingDepthExceeded(String),
}

/// Shared vocabulary re-exported for implementers of the individual modules.
pub mod prelude {
    pub use crate::bridge::{EconomyProvider, EssentialsProvider, PermissionProvider, TabProvider};
    pub use crate::{
        Closure, Expansion, ExpansionType, ItemSnapshot, NestedResolver, PapiConfig, PapiError,
        PlaceholderContext, PlayerId, PlayerRef, PlayerSnapshot, Position, RegistrationContext,
        ServerSnapshot,
    };
}
