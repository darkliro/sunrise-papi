//! Wave 1 integration coverage: scanner, registry/lifecycle, engine, config, time/date and
//! built-in-style `player` / `server` / `vault` expansions wired through the bridge traits.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use sunrise_papi::bridge::{EconomyProvider, PermissionProvider};
use sunrise_papi::config::{CloudSort, ConfigWarning};
use sunrise_papi::engine::{DEFAULT_MAX_NESTING_DEPTH, PlaceholderEngine};
use sunrise_papi::parser::{
    RelationalMatch, contains_bracket_placeholders, contains_placeholders, resolve_with,
    scan_relational,
};
use sunrise_papi::registry::{PapiRegistry, RegistryHooks};
use sunrise_papi::timefmt::{
    JavaDateFormat, TimeFormat, TimeSuffixes, format_time_in_seconds, format_unix, get_remaining,
    get_time,
};
use sunrise_papi::{
    Closure, Expansion, ExpansionType, PapiConfig, PapiError, PlayerRef, PlayerSnapshot,
    RegistrationContext, ServerSnapshot,
};

static NO_PLUGINS: LazyLock<BTreeSet<String>> = LazyLock::new(BTreeSet::new);

fn registration() -> RegistrationContext<'static> {
    RegistrationContext {
        enabled_plugins: &NO_PLUGINS,
        server_version: "1.21.4",
    }
}

fn context_with(plugins: &BTreeSet<String>) -> RegistrationContext<'_> {
    RegistrationContext {
        enabled_plugins: plugins,
        server_version: "1.21.4",
    }
}

// ---------------------------------------------------------------------------
// Test doubles
// ---------------------------------------------------------------------------

struct MapExpansion {
    id: String,
    map: BTreeMap<String, Option<String>>,
}

impl MapExpansion {
    fn new(id: &str, entries: &[(&str, Option<&str>)]) -> Self {
        Self {
            id: id.to_string(),
            map: entries
                .iter()
                .map(|(key, value)| (key.to_string(), value.map(str::to_string)))
                .collect(),
        }
    }
}

impl Expansion for MapExpansion {
    fn identifier(&self) -> &str {
        &self.id
    }

    fn author(&self) -> &str {
        "tests"
    }

    fn version(&self) -> &str {
        "1.0"
    }

    fn on_request(
        &self,
        _context: &sunrise_papi::PlaceholderContext<'_>,
        params: &str,
    ) -> Option<String> {
        self.map.get(params).cloned().flatten()
    }
}

struct LifecycleExpansion {
    id: String,
    persist: bool,
    can: bool,
    log: Arc<Mutex<Vec<String>>>,
}

impl LifecycleExpansion {
    fn new(id: &str, persist: bool, can: bool, log: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            id: id.to_string(),
            persist,
            can,
            log,
        }
    }

    fn record(&self, event: &str) {
        self.log
            .lock()
            .unwrap()
            .push(format!("{event}:{}", self.id));
    }
}

impl Expansion for LifecycleExpansion {
    fn identifier(&self) -> &str {
        &self.id
    }

    fn author(&self) -> &str {
        "tests"
    }

    fn version(&self) -> &str {
        "1.0"
    }

    fn persist(&self) -> bool {
        self.persist
    }

    fn can_register(&self, _context: &RegistrationContext<'_>) -> bool {
        self.can
    }

    fn start(&self) {
        self.record("start");
    }

    fn stop(&self) {
        self.record("stop");
    }

    fn clear(&self) {
        self.record("clear");
    }

    fn cleanup(&self, player: &PlayerRef) {
        self.log
            .lock()
            .unwrap()
            .push(format!("cleanup:{}:{}", self.id, player.name));
    }
}

struct NestedExpansion;

impl Expansion for NestedExpansion {
    fn identifier(&self) -> &str {
        "nest"
    }
    fn author(&self) -> &str {
        "tests"
    }
    fn version(&self) -> &str {
        "1.0"
    }
    fn on_request(
        &self,
        context: &sunrise_papi::PlaceholderContext<'_>,
        _params: &str,
    ) -> Option<String> {
        Some(context.resolve_nested("%map_name%"))
    }
}

struct CycleExpansion {
    calls: Arc<AtomicUsize>,
}

impl Expansion for CycleExpansion {
    fn identifier(&self) -> &str {
        "cycle"
    }
    fn author(&self) -> &str {
        "tests"
    }
    fn version(&self) -> &str {
        "1.0"
    }
    fn on_request(
        &self,
        context: &sunrise_papi::PlaceholderContext<'_>,
        _params: &str,
    ) -> Option<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Some(context.resolve_nested("%cycle_x%"))
    }
}

struct RelationalFriend;

impl Expansion for RelationalFriend {
    fn identifier(&self) -> &str {
        "friend"
    }
    fn author(&self) -> &str {
        "tests"
    }
    fn version(&self) -> &str {
        "1.0"
    }
    fn on_relational(
        &self,
        one: &PlayerSnapshot,
        two: &PlayerSnapshot,
        params: &str,
    ) -> Option<String> {
        Some(format!("{}->{}:{params}", one.name, two.name))
    }
}

struct PlayerBridgeExpansion;

impl Expansion for PlayerBridgeExpansion {
    fn identifier(&self) -> &str {
        "player"
    }
    fn author(&self) -> &str {
        "tests"
    }
    fn version(&self) -> &str {
        "2.0.9"
    }
    fn on_request(
        &self,
        context: &sunrise_papi::PlaceholderContext<'_>,
        params: &str,
    ) -> Option<String> {
        let Some(player) = context.player else {
            return Some(String::new());
        };

        match params {
            "name" => Some(player.name.clone()),
            "uuid" => Some(player.uuid.clone()),
            "online" => Some(context.boolean(player.online)),
            "whitelisted" => Some(context.boolean(player.whitelisted)),
            "world" => Some(player.world.clone()),
            "gamemode" => Some(player.gamemode.clone()),
            "health" => Some(format!("{:.1}", player.health)),
            _ => None,
        }
    }
}

struct ServerBridgeExpansion;

impl Expansion for ServerBridgeExpansion {
    fn identifier(&self) -> &str {
        "server"
    }
    fn author(&self) -> &str {
        "tests"
    }
    fn version(&self) -> &str {
        "2.1.0"
    }
    fn on_request(
        &self,
        context: &sunrise_papi::PlaceholderContext<'_>,
        params: &str,
    ) -> Option<String> {
        let server = context.server;

        match params {
            "name" => Some(server.name.clone()),
            "online" => Some(server.online.to_string()),
            "max_players" => Some(server.max_players.to_string()),
            "tps" => Some(
                server
                    .tps
                    .iter()
                    .map(|value| format!("{value:.1}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => params.strip_prefix("time_").map(|pattern| {
                format_unix(pattern, context.now_unix)
                    .unwrap_or_else(|_| "invalid date format".to_string())
            }),
        }
    }
}

struct FakeEconomy {
    balance: f64,
    digits: i32,
}

impl EconomyProvider for FakeEconomy {
    fn balance(&self, _player: &PlayerRef) -> f64 {
        self.balance
    }

    fn fractional_digits(&self) -> i32 {
        self.digits
    }
}

struct FakePermissions;

impl PermissionProvider for FakePermissions {
    fn primary_group(&self, _player: &PlayerRef) -> Option<String> {
        Some("Admin".to_string())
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

    fn has(&self, _player: &PlayerRef, node: &str) -> bool {
        node == "essentials.fly"
    }
}

struct VaultBridgeExpansion {
    economy: Option<Arc<dyn EconomyProvider>>,
    permission: Option<Arc<dyn PermissionProvider>>,
}

impl Expansion for VaultBridgeExpansion {
    fn identifier(&self) -> &str {
        "vault"
    }
    fn author(&self) -> &str {
        "tests"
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
    fn on_request(
        &self,
        context: &sunrise_papi::PlaceholderContext<'_>,
        params: &str,
    ) -> Option<String> {
        let player = PlayerRef::new(context.player?.id, context.player?.name.clone());

        if params == "eco_balance" {
            let economy = self.economy.as_ref()?;
            let decimals = economy.fractional_digits().max(2) as usize;
            return Some(format!("{:.*}", decimals, economy.balance(&player)));
        }

        if params == "group" {
            return self
                .permission
                .as_ref()?
                .primary_group(&player)
                .map(|group| group.to_ascii_lowercase());
        }

        if let Some(node) = params.strip_prefix("haspermission_") {
            let allowed = self.permission.as_ref()?.has(&player, node);
            return Some(context.boolean(allowed));
        }

        None
    }
}

fn sample_player() -> PlayerSnapshot {
    PlayerSnapshot {
        id: 42,
        name: "Alex".to_string(),
        uuid: "00000000-0000-0000-0000-00000000002a".to_string(),
        online: true,
        whitelisted: false,
        world: "world_nether".to_string(),
        gamemode: "SURVIVAL".to_string(),
        health: 19.5,
        ..PlayerSnapshot::default()
    }
}

fn sample_server() -> ServerSnapshot {
    ServerSnapshot {
        name: "Sunrise".to_string(),
        online: 12,
        max_players: 100,
        tps: [19.9, 20.0, 21.0],
        ..ServerSnapshot::default()
    }
}

fn register(
    registry: &PapiRegistry,
    config: &mut PapiConfig,
    expansion: Arc<dyn Expansion>,
) -> bool {
    registry
        .register(expansion, ExpansionType::Internal, &registration(), config)
        .unwrap()
}

// ---------------------------------------------------------------------------
// W1-A: scanner
// ---------------------------------------------------------------------------

#[test]
fn percent_scanner_matches_upstream_table() {
    let resolve = |text: &str| {
        resolve_with(text, Closure::Percent, |identifier, params| {
            match (identifier, params) {
                ("player", "name") => Some("Steve".to_string()),
                ("player", "display name") => Some("Display Name".to_string()),
                ("empty", "x") => Some(String::new()),
                ("echo", params) => Some(params.to_ascii_uppercase()),
                ("dup", "x") => Some("%player_name%".to_string()),
                _ => None,
            }
        })
    };

    assert_eq!(resolve("Hi %player_name%!"), "Hi Steve!");
    assert_eq!(resolve("%PLAYER_name%"), "Steve");
    assert_eq!(resolve("%player_display name%"), "Display Name");
    assert_eq!(resolve("%echo_MiXeD%"), "MIXED");
    assert_eq!(resolve("%empty_x%"), "");
    assert_eq!(resolve("%player%"), "%player%");
    assert_eq!(resolve("%%"), "%%");
    assert_eq!(resolve("%_x%"), "%_x%");
    assert_eq!(resolve("%unknown_x%"), "%unknown_x%");
    assert_eq!(resolve("%Unknown_x%"), "%Unknown_x%");
    assert_eq!(resolve("%a b_c%"), "%a b_c%");
    assert_eq!(resolve("x %a b_c% %player_name%"), "x %a b_c% Steve");
    assert_eq!(resolve("abc%def"), "abc%def");
    assert_eq!(resolve("%dup_x%"), "%player_name%");
}

#[test]
fn bracket_scanner_matches_upstream_table() {
    let resolve = |text: &str| {
        resolve_with(text, Closure::Bracket, |identifier, params| {
            match (identifier, params) {
                ("player", "name") => Some("Steve".to_string()),
                _ => None,
            }
        })
    };

    assert_eq!(resolve("Hi {PLAYER_name}"), "Hi Steve");
    assert_eq!(resolve("{player_name"), "{player_name");
    assert_eq!(resolve("{player}"), "{player}");
    assert_eq!(resolve("{}"), "{}");
    assert_eq!(resolve("{_x}"), "{_x}");
    assert_eq!(resolve("{a b_c}"), "{a b_c}");
}

#[test]
fn contains_checks_are_presence_only() {
    assert!(contains_placeholders("%a_b%"));
    assert!(contains_placeholders("50% off, 20% more"));
    assert!(!contains_placeholders("50% off"));
    assert!(!contains_placeholders(""));
    assert!(contains_bracket_placeholders("{a_b}"));
    assert!(!contains_bracket_placeholders("{a_b"));
    assert!(!contains_bracket_placeholders("a_b}"));
}

#[test]
fn relational_scan_rules() {
    assert_eq!(scan_relational("%rel_foo%"), Vec::new());
    assert_eq!(scan_relational("%rel__bar%"), Vec::new());
    assert_eq!(scan_relational("%REL_foo_bar%"), Vec::new());
    assert_eq!(scan_relational("plain text"), Vec::new());
    assert_eq!(
        scan_relational("%rel_Friend_Some Params%"),
        vec![RelationalMatch {
            start: 0,
            end: 24,
            identifier: "friend".to_string(),
            params: "Some Params".to_string(),
        }]
    );
    assert_eq!(scan_relational("%rel_foo_bar% x %rel_foo_baz%").len(), 2);
}

// ---------------------------------------------------------------------------
// W1-B: registry and lifecycle
// ---------------------------------------------------------------------------

#[test]
fn trait_surface_defaults_to_identifier() {
    let expansion = MapExpansion::new("player", &[]);
    assert_eq!(expansion.name(), "player");
    assert!(expansion.placeholders().is_empty());
    assert_eq!(expansion.required_plugin(), None);
    assert!(!expansion.persist());
}

#[test]
fn registry_gates_and_case_insensitive_lookup() {
    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();

    assert!(register(
        &registry,
        &mut config,
        Arc::new(MapExpansion::new("Player", &[]))
    ));
    assert!(registry.is_registered("player"));
    assert!(registry.is_registered("PLAYER"));
    assert!(registry.get("pLaYeR").is_some());
    assert_eq!(registry.identifiers(), vec!["player".to_string()]);
    assert!(registry.find_by_name("PLAYER").is_some());
    assert!(!registry.unregister("missing"));

    let empty = MapExpansion::new("", &[]);
    let error = registry
        .register(
            Arc::new(empty),
            ExpansionType::Internal,
            &registration(),
            &mut config,
        )
        .unwrap_err();
    assert!(matches!(error, PapiError::InvalidIdentifier(_)));
}

#[test]
fn external_duplicates_are_rejected_and_internal_replaces() {
    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();

    assert!(
        registry
            .register(
                Arc::new(MapExpansion::new("dup", &[])),
                ExpansionType::External,
                &registration(),
                &mut config
            )
            .unwrap()
    );
    assert!(
        !registry
            .register(
                Arc::new(MapExpansion::new("dup", &[])),
                ExpansionType::External,
                &registration(),
                &mut config
            )
            .unwrap()
    );
    assert!(
        registry
            .register(
                Arc::new(MapExpansion::new("dup", &[])),
                ExpansionType::Internal,
                &registration(),
                &mut config
            )
            .unwrap()
    );
}

#[test]
fn required_plugin_gate_uses_enabled_plugins() {
    struct RequiresVault;

    impl Expansion for RequiresVault {
        fn identifier(&self) -> &str {
            "needs-vault"
        }
        fn author(&self) -> &str {
            "tests"
        }
        fn version(&self) -> &str {
            "1"
        }
        fn required_plugin(&self) -> Option<&str> {
            Some("Vault")
        }
    }

    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();

    assert!(
        !registry
            .register(
                Arc::new(RequiresVault),
                ExpansionType::Internal,
                &registration(),
                &mut config
            )
            .unwrap()
    );

    let plugins = BTreeSet::from(["vault".to_string()]);
    assert!(
        registry
            .register(
                Arc::new(RequiresVault),
                ExpansionType::Internal,
                &context_with(&plugins),
                &mut config
            )
            .unwrap()
    );
}

#[test]
fn lifecycle_hooks_fire_in_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let hook_log = Arc::clone(&log);

    let registry = PapiRegistry::with_hooks(RegistryHooks {
        before_register: Some(Arc::new(|_expansion| true)),
        after_register: Some(Arc::new(move |expansion| {
            hook_log
                .lock()
                .unwrap()
                .push(format!("after:{}", expansion.identifier()));
        })),
        after_unregister: Some(Arc::new({
            let log = Arc::clone(&log);
            move |expansion| {
                log.lock()
                    .unwrap()
                    .push(format!("unregister:{}", expansion.identifier()));
            }
        })),
    });

    let mut config = PapiConfig::default();
    let expansion = Arc::new(LifecycleExpansion::new(
        "life",
        false,
        true,
        Arc::clone(&log),
    ));

    assert!(
        registry
            .register(
                expansion,
                ExpansionType::Internal,
                &registration(),
                &mut config
            )
            .unwrap()
    );
    assert!(registry.unregister("life"));

    assert_eq!(
        log.lock().unwrap().as_slice(),
        [
            "after:life",
            "start:life",
            "unregister:life",
            "stop:life",
            "clear:life"
        ]
    );
}

#[test]
fn cancelling_hook_blocks_registration() {
    let registry = PapiRegistry::with_hooks(RegistryHooks {
        before_register: Some(Arc::new(|_expansion| false)),
        after_register: None,
        after_unregister: None,
    });

    let mut config = PapiConfig::default();
    let log = Arc::new(Mutex::new(Vec::new()));
    let expansion = Arc::new(LifecycleExpansion::new(
        "blocked",
        false,
        true,
        Arc::clone(&log),
    ));

    assert!(
        !registry
            .register(
                expansion,
                ExpansionType::Internal,
                &registration(),
                &mut config
            )
            .unwrap()
    );
    assert!(!registry.is_registered("blocked"));
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn reload_keeps_persistent_expansions() {
    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();
    let log = Arc::new(Mutex::new(Vec::new()));

    register(
        &registry,
        &mut config,
        Arc::new(LifecycleExpansion::new("tab", true, true, Arc::clone(&log))),
    );
    register(
        &registry,
        &mut config,
        Arc::new(LifecycleExpansion::new(
            "other",
            false,
            true,
            Arc::clone(&log),
        )),
    );

    assert_eq!(registry.unregister_all_non_persistent(), 1);
    assert!(registry.is_registered("tab"));
    assert!(!registry.is_registered("other"));
    assert_eq!(registry.entries().len(), 1);
}

#[test]
fn cleanup_fans_out_to_every_expansion() {
    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();
    let log = Arc::new(Mutex::new(Vec::new()));

    register(
        &registry,
        &mut config,
        Arc::new(LifecycleExpansion::new("a", false, true, Arc::clone(&log))),
    );
    register(
        &registry,
        &mut config,
        Arc::new(LifecycleExpansion::new("b", true, true, Arc::clone(&log))),
    );

    registry.cleanup(&PlayerRef::new(7, "Alex"));

    assert_eq!(
        log.lock().unwrap().as_slice(),
        ["start:a", "start:b", "cleanup:a:Alex", "cleanup:b:Alex"]
    );
}

#[test]
fn configurable_defaults_fill_missing_and_delete_nulls() {
    struct Defaults;

    impl Expansion for Defaults {
        fn identifier(&self) -> &str {
            "conf"
        }
        fn author(&self) -> &str {
            "tests"
        }
        fn version(&self) -> &str {
            "1"
        }
        fn defaults(&self) -> BTreeMap<String, toml::Value> {
            BTreeMap::from([
                ("keep".to_string(), toml::Value::String("new".to_string())),
                ("add".to_string(), toml::Value::Integer(3)),
                ("gone".to_string(), toml::Value::String("null".to_string())),
            ])
        }
    }

    let registry = PapiRegistry::new();
    let mut config = PapiConfig::default();
    config.expansions.insert(
        "conf".to_string(),
        BTreeMap::from([
            ("keep".to_string(), toml::Value::String("old".to_string())),
            ("gone".to_string(), toml::Value::Boolean(true)),
        ]),
    );

    register(&registry, &mut config, Arc::new(Defaults));

    assert_eq!(
        config.expansion_value("conf", "keep"),
        Some(&toml::Value::String("old".to_string()))
    );
    assert_eq!(
        config.expansion_value("conf", "add"),
        Some(&toml::Value::Integer(3))
    );
    assert_eq!(config.expansion_value("conf", "gone"), None);
}

// ---------------------------------------------------------------------------
// W1-C: engine
// ---------------------------------------------------------------------------

fn engine_with(expansions: Vec<Arc<dyn Expansion>>) -> PlaceholderEngine {
    let registry = Arc::new(PapiRegistry::new());
    let mut config = PapiConfig::default();
    for expansion in expansions {
        register(&registry, &mut config, expansion);
    }
    PlaceholderEngine::new(registry, Arc::new(config))
}

#[test]
fn engine_resolves_percent_and_bracket() {
    let engine = engine_with(vec![Arc::new(MapExpansion::new(
        "map",
        &[("name", Some("Steve")), ("empty", Some("")), ("none", None)],
    ))]);
    let server = sample_server();

    assert_eq!(
        engine.set_placeholders(&server, None, "Hi %MAP_name%!"),
        "Hi Steve!"
    );
    assert_eq!(engine.set_placeholders(&server, None, "%map_empty%"), "");
    assert_eq!(
        engine.set_placeholders(&server, None, "%map_none%"),
        "%map_none%"
    );
    assert_eq!(
        engine.set_bracket_placeholders(&server, None, "{map_name} {map_none}"),
        "Steve {map_none}"
    );
}

#[test]
fn engine_list_apis_preserve_order() {
    let engine = engine_with(vec![Arc::new(MapExpansion::new(
        "map",
        &[("name", Some("Steve"))],
    ))]);
    let server = sample_server();
    let lines = vec![
        "%map_name%".to_string(),
        "literal".to_string(),
        "%map_missing%".to_string(),
    ];

    assert_eq!(
        engine.set_placeholders_list(&server, None, &lines),
        vec!["Steve", "literal", "%map_missing%"]
    );
    assert_eq!(
        engine.set_bracket_placeholders_list(&server, None, &lines),
        lines
    );
}

#[test]
fn engine_relational_replaces_every_occurrence_indexed() {
    let engine = engine_with(vec![Arc::new(RelationalFriend)]);
    let one = sample_player();
    let two = PlayerSnapshot {
        id: 43,
        name: "Sam".to_string(),
        ..PlayerSnapshot::default()
    };

    let resolved = engine.set_relational_placeholders(
        &one,
        &two,
        "%rel_friend_a% and %rel_friend_b% but %rel_other_c%",
    );

    assert_eq!(resolved, "Alex->Sam:a and Alex->Sam:b but %rel_other_c%");
    assert!(
        engine.set_relational_placeholders_list(&one, &two, &["%rel_friend_x%".to_string()])
            == vec!["Alex->Sam:x".to_string()]
    );
}

#[test]
fn engine_nested_resolution_and_cycle_budget() {
    let engine = engine_with(vec![
        Arc::new(MapExpansion::new("map", &[("name", Some("Steve"))])),
        Arc::new(NestedExpansion),
    ]);
    let server = sample_server();

    assert_eq!(engine.set_placeholders(&server, None, "%nest_x%"), "Steve");

    let calls = Arc::new(AtomicUsize::new(0));
    let cycle_engine = engine_with(vec![Arc::new(CycleExpansion {
        calls: Arc::clone(&calls),
    })]);

    assert_eq!(
        cycle_engine.set_placeholders(&server, None, "%cycle_x%"),
        "%cycle_x%"
    );
    assert!(calls.load(Ordering::SeqCst) <= DEFAULT_MAX_NESTING_DEPTH + 1);
}

#[test]
fn boolean_configuration_is_used_by_expansions() {
    let registry = Arc::new(PapiRegistry::new());
    let mut config = PapiConfig {
        boolean_true: "yes".to_string(),
        boolean_false: "no".to_string(),
        ..PapiConfig::default()
    };

    register(&registry, &mut config, Arc::new(PlayerBridgeExpansion));
    let engine = PlaceholderEngine::new(registry, Arc::new(config));
    let player = sample_player();

    assert_eq!(
        engine.set_placeholders(&sample_server(), Some(&player), "%player_online%"),
        "yes"
    );
    assert_eq!(
        engine.set_placeholders(&sample_server(), Some(&player), "%player_whitelisted%"),
        "no"
    );
}

// ---------------------------------------------------------------------------
// W1-D: configuration
// ---------------------------------------------------------------------------

#[test]
fn config_loads_shipped_schema_and_defaults() {
    let config = PapiConfig::from_toml_str(
        r#"
        check_updates = false
        cloud_enabled = false
        cloud_sorting = "latest"
        date_format = "yyyy-MM-dd HH:mm"
        detect_malicious_expansions = false
        use_adventure_provided_replacer = true
        debug = true

        [boolean]
        'true' = "yes"
        'false' = "no"
        "#,
    )
    .unwrap();

    assert!(!config.check_updates);
    assert!(!config.cloud_enabled);
    assert!(!config.detect_malicious_expansions);
    assert!(config.use_adventure_provided_replacer);
    assert!(config.debug);
    assert_eq!(config.cloud_sort(), Some(CloudSort::Latest));
    assert_eq!(config.boolean(true), "yes");
    assert_eq!(config.boolean(false), "no");
    assert!(config.validate().is_empty());
}

#[test]
fn config_partial_uses_code_defaults_and_ignores_unknowns() {
    let config = PapiConfig::from_toml_str(
        r#"
        unknown_key = 42

        [unknown_section]
        anything = true
        "#,
    )
    .unwrap();

    let defaults = PapiConfig::default();
    assert_eq!(config, defaults);
    assert_eq!(config.boolean(true), "true");
    assert_eq!(config.cloud_sort(), Some(CloudSort::Name));
}

#[test]
fn config_flattens_expansion_sections() {
    let config = PapiConfig::from_toml_str(
        r#"
        [expansions.Player]
        ping_color.high = "red"
        ping_value.medium = 100

        [expansions.vault]
        formatting.k = "K"
        "#,
    )
    .unwrap();

    assert_eq!(
        config.expansion_value("PLAYER", "ping_color.high"),
        Some(&toml::Value::String("red".to_string()))
    );
    assert_eq!(
        config.expansion_value("player", "ping_value.medium"),
        Some(&toml::Value::Integer(100))
    );
    assert_eq!(
        config.expansion_value("vault", "formatting.k"),
        Some(&toml::Value::String("K".to_string()))
    );
    assert_eq!(config.expansion_value("player", "missing"), None);
}

#[test]
fn config_roundtrips_through_toml() {
    let source = r#"
    check_updates = false
    cloud_sorting = "author"

    [boolean]
    'true' = "on"
    'false' = "off"

    [expansions.tab]
    replace.cycle = 5
    "#;

    let config = PapiConfig::from_toml_str(source).unwrap();
    let encoded = config.to_toml_string().unwrap();
    let decoded = PapiConfig::from_toml_str(&encoded).unwrap();
    assert_eq!(config, decoded);
}

#[test]
fn config_loads_from_disk_and_reports_bad_types() {
    let path = std::env::temp_dir().join(format!("sunrise-papi-{}.toml", std::process::id()));
    std::fs::write(&path, "debug = true\n").unwrap();
    let config = PapiConfig::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    assert!(config.debug);
    assert!(matches!(
        PapiConfig::from_toml_str("debug = \"yes\""),
        Err(PapiError::Config(_))
    ));
}

#[test]
fn validation_flags_bad_date_and_sort() {
    let config = PapiConfig {
        date_format: "yyyy-MM-dd z".to_string(),
        cloud_sorting: "bogus".to_string(),
        ..PapiConfig::default()
    };

    let warnings: Vec<ConfigWarning> = config.validate();
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].0.contains("date_format"));
    assert!(warnings[1].0.contains("cloud_sorting"));
    assert_eq!(config.cloud_sort(), None);
}

// ---------------------------------------------------------------------------
// W1-E: time and date formatting
// ---------------------------------------------------------------------------

#[test]
fn java_date_patterns() {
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
        format_unix("EEE MMM d yy h:mm a", 946_684_800).unwrap(),
        "Sat Jan 1 00 12:00 AM"
    );
    assert_eq!(
        format_unix("yyyy 'at' HH:mm", 1_700_000_000).unwrap(),
        "2023 at 22:13"
    );
}

#[test]
fn java_date_pattern_rejects_unknown_letters() {
    assert!(JavaDateFormat::new("yyyy-MM-dd q").is_err());
    assert!(JavaDateFormat::new("yyyy 'oops").is_err());
    assert!(JavaDateFormat::new("yyyy-MM-dd HH:mm:ss").is_ok());
}

#[test]
fn duration_helpers_match_timeutil() {
    assert_eq!(get_time(0), "");
    assert_eq!(get_time(90_061), "1d 1h 1m 1s");
    assert_eq!(get_time(3_661), "1h 1m 1s");

    assert_eq!(get_remaining(90_061, TimeFormat::Days), "1");
    assert_eq!(get_remaining(90_061, TimeFormat::Hours), "1");
    assert_eq!(get_remaining(90_061, TimeFormat::Minutes), "1");
    assert_eq!(get_remaining(90_061, TimeFormat::Seconds), "1");
    assert_eq!(get_remaining(3_661, TimeFormat::Days), "0");
    assert_eq!(get_remaining(3_661, TimeFormat::Minutes), "1");
}

#[test]
fn server_duration_supports_weeks_and_suffixes() {
    let seconds = 2 * 604_800 + 3 * 86_400 + 4 * 3_600 + 5 * 60 + 6;
    assert_eq!(
        format_time_in_seconds(seconds, &TimeSuffixes::default()),
        "2w 3d 4h 5m 6s"
    );

    let suffixes = TimeSuffixes {
        week: " weeks".to_string(),
        day: " days".to_string(),
        hour: " hours".to_string(),
        minute: " minutes".to_string(),
        second: " seconds".to_string(),
    };
    assert_eq!(
        format_time_in_seconds(604_800 + 60, &suffixes),
        "1 weeks 1 minutes"
    );
    assert_eq!(format_time_in_seconds(0, &suffixes), "");
}

// ---------------------------------------------------------------------------
// Built-in-style player / server / vault bridge coverage
// ---------------------------------------------------------------------------

#[test]
fn player_bridge_serves_offline_null_player_as_empty() {
    let engine = engine_with(vec![Arc::new(PlayerBridgeExpansion)]);
    let server = sample_server();
    let player = sample_player();

    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%player_name%"),
        "Alex"
    );
    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%player_uuid%"),
        player.uuid.as_str()
    );
    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%player_world%"),
        "world_nether"
    );
    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%player_health%"),
        "19.5"
    );
    assert_eq!(engine.set_placeholders(&server, None, "%player_name%"), "");
}

#[test]
fn server_bridge_serves_counts_tps_and_time() {
    let registry = Arc::new(PapiRegistry::new());
    let mut config = PapiConfig {
        date_format: "yyyy-MM-dd".to_string(),
        ..PapiConfig::default()
    };
    register(&registry, &mut config, Arc::new(ServerBridgeExpansion));

    let engine = PlaceholderEngine::new(registry, Arc::new(config));
    let server = sample_server();

    assert_eq!(
        engine.set_placeholders(&server, None, "%server_name%"),
        "Sunrise"
    );
    assert_eq!(
        engine.set_placeholders(&server, None, "%server_online%"),
        "12"
    );
    assert_eq!(
        engine.set_placeholders(&server, None, "%server_tps%"),
        "19.9, 20.0, 21.0"
    );

    let mut context = sunrise_papi::PlaceholderContext::new(&server, engine.config());
    context.now_unix = 0;
    assert_eq!(
        ServerBridgeExpansion.on_request(&context, "time_yyyy"),
        Some("1970".to_string())
    );
}

#[test]
fn vault_bridge_uses_economy_and_permission_providers() {
    let registry = Arc::new(PapiRegistry::new());
    let mut config = PapiConfig::default();
    register(
        &registry,
        &mut config,
        Arc::new(VaultBridgeExpansion {
            economy: Some(Arc::new(FakeEconomy {
                balance: 1234.5678,
                digits: 2,
            })),
            permission: Some(Arc::new(FakePermissions)),
        }),
    );

    let engine = PlaceholderEngine::new(registry, Arc::new(config));
    let server = sample_server();
    let player = sample_player();

    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%vault_eco_balance%"),
        "1234.57"
    );
    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%vault_group%"),
        "admin"
    );
    assert_eq!(
        engine.set_placeholders(
            &server,
            Some(&player),
            "%vault_haspermission_essentials.fly%"
        ),
        "true"
    );
    assert_eq!(
        engine.set_placeholders(&server, Some(&player), "%vault_haspermission_other%"),
        "false"
    );
    assert_eq!(
        engine.set_placeholders(&server, None, "%vault_eco_balance%"),
        "%vault_eco_balance%"
    );
}

#[test]
fn vault_bridge_respects_fractional_digits() {
    let registry = Arc::new(PapiRegistry::new());
    let mut config = PapiConfig::default();
    register(
        &registry,
        &mut config,
        Arc::new(VaultBridgeExpansion {
            economy: Some(Arc::new(FakeEconomy {
                balance: 1234.5678,
                digits: 4,
            })),
            permission: None,
        }),
    );

    let engine = PlaceholderEngine::new(registry, Arc::new(config));
    assert_eq!(
        engine.set_placeholders(
            &sample_server(),
            Some(&sample_player()),
            "%vault_eco_balance%"
        ),
        "1234.5678"
    );
}
