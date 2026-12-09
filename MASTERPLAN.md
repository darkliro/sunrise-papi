# `sunrise-papi` Masterplan

Execution plan for a pure, transport-agnostic PlaceholderAPI engine (`sunrise-papi`) that gives
Sunrise the exact placeholder surface its plugins consume (`sunrise-tab`, `sunrise-essentials`,
`sunrise-vault`), with no JVM, no jars and no eCloud network dependency.

Every wave is split into **strictly disjoint file ownership** so parallel workers can implement and
unit-test simultaneously without merge conflicts. Workers must not edit files they do not own
(especially `src/lib.rs` and `Cargo.toml`).

Oracle pins and behaviour tables: see [PARITY_AUDIT.md](PARITY_AUDIT.md). Feature ids: see
[PARITY_LEDGER.toml](PARITY_LEDGER.toml).

---

## 0. Target layout

```text
sunrise-papi/
├── Cargo.toml
├── PARITY_AUDIT.md
├── PARITY_LEDGER.toml
├── MASTERPLAN.md
├── src/
│   ├── lib.rs                    # Wave 0 seam (types, traits, prelude) — lead only
│   ├── bridge.rs                 # Wave 0 seam (provider traits) — lead only
│   ├── parser.rs                 # W1-A
│   ├── registry.rs               # W1-B
│   ├── engine.rs                 # W1-C
│   ├── config.rs                 # W1-D
│   ├── timefmt.rs                # W1-E
│   ├── expansions/
│   │   ├── mod.rs                # W2-F
│   │   ├── player.rs             # W2-A-0
│   │   ├── player_position.rs    # W2-A-1
│   │   ├── player_stats.rs       # W2-A-2
│   │   ├── player_inventory.rs   # W2-A-3
│   │   ├── server.rs             # W2-B
│   │   ├── vault.rs              # W2-C
│   │   ├── essentials.rs         # W2-D
│   │   └── tab.rs                # W2-E
│   ├── commands.rs               # W3-A
│   ├── dump.rs                   # W3-B
│   ├── cloud.rs                  # W3-C
│   ├── msg.rs                    # W3-D
│   ├── adapters/                 # W4-A (feature-gated, added at Wave 4)
│   └── facade.rs                 # W4-B (added at Wave 4)
└── tests/
    └── parity.rs                 # W4-B
```

Dependencies stay minimal: `serde`, `thiserror`, `toml`. Adaptors add optional path deps at Wave 4
only. No async runtime, no HTTP client, no regex crate (the scanner is hand-written).

---

## Wave 0 — Shared seam (landed, lead-owned)

`src/lib.rs` and `src/bridge.rs` are **frozen** for Waves 1–3. They already compile; module files
exist as documented stubs. Do not edit them.

### Core vocabulary (`src/lib.rs`)

```rust
pub type PlayerId = u128;

pub struct PlayerRef { pub id: PlayerId, pub name: String }

pub enum Closure { Percent, Bracket }        // head()/tail()
pub enum ExpansionType { Internal, External }

pub struct Position { world, x, y, z, yaw, pitch }
pub struct ItemSnapshot { material, display_name, amount, durability, max_durability,
                          custom_model_data, enchantments: BTreeMap<String, i32> }
pub struct PlayerSnapshot { /* identity, location, vitals, inventory, account — see source */ }
pub struct ServerSnapshot { /* name, variant, version, tps[3], ram_*, counts */ }

pub struct PapiConfig { check_updates, cloud_enabled, cloud_sorting, boolean_true,
                        boolean_false, date_format, detect_malicious_expansions,
                        use_adventure_provided_replacer, debug,
                        expansions: BTreeMap<String, BTreeMap<String, toml::Value>> }
impl PapiConfig {
    pub fn boolean(&self, value: bool) -> String;
    pub fn boolean_true(&self) -> &str;
    pub fn boolean_false(&self) -> &str;
    pub fn expansion_value(&self, identifier: &str, key: &str) -> Option<&toml::Value>;
}

pub struct PlaceholderContext<'a> {
    pub player: Option<&'a PlayerSnapshot>,
    pub server: &'a ServerSnapshot,
    pub config: &'a PapiConfig,
    pub now_unix: i64,
    pub nested: Option<&'a dyn NestedResolver>,
}
impl<'a> PlaceholderContext<'a> {
    pub fn new(server: &'a ServerSnapshot, config: &'a PapiConfig) -> Self;
    pub fn with_player(self, player: Option<&'a PlayerSnapshot>) -> Self;
    pub fn with_nested(self, nested: &'a dyn NestedResolver) -> Self;
    pub fn resolve_nested(&self, text: &str) -> String;
    pub fn boolean(&self, value: bool) -> String;
}

pub trait NestedResolver: Send + Sync {
    fn resolve_text(&self, player: Option<&PlayerSnapshot>, text: &str) -> String;
}

pub struct RegistrationContext<'a> {
    pub enabled_plugins: &'a BTreeSet<String>,
    pub server_version: &'a str,
}

pub trait Expansion: Send + Sync {
    fn identifier(&self) -> &str;
    fn author(&self) -> &str;
    fn version(&self) -> &str;
    fn name(&self) -> &str { self.identifier() }
    fn placeholders(&self) -> &[String] { &[] }
    fn required_plugin(&self) -> Option<&str> { None }
    fn persist(&self) -> bool { false }
    fn defaults(&self) -> BTreeMap<String, toml::Value> { BTreeMap::new() }
    fn can_register(&self, ctx: &RegistrationContext<'_>) -> bool;
    fn on_request(&self, ctx: &PlaceholderContext<'_>, params: &str) -> Option<String> { None }
    fn on_relational(&self, one: &PlayerSnapshot, two: &PlayerSnapshot, params: &str) -> Option<String> { None }
    fn start(&self) {}
    fn stop(&self) {}
    fn clear(&self) {}
    fn cleanup(&self, player: &PlayerRef) {}
}

pub enum PapiError { InvalidIdentifier, DuplicateIdentifier, NotRegistered, Config, NestingDepthExceeded }
```

`on_request` returning `None` = literal restore; `Some("")` = empty value. This distinction is
load-bearing parity (see audit §3).

### Provider traits (`src/bridge.rs`)

`EconomyProvider`, `PermissionProvider`, `EssentialsProvider` (+ `HomeEntry`, `KitStatus`),
`TabProvider`. These are the only seam between this crate and `sunrise-vault` /
`sunrise-essentials` / `sunrise-tab` types; adapters land in Wave 4.

---

## Wave 1 — Core engine (5 parallel slices)

| Slice | Ledger ids | Owned file | Depends on |
| --- | --- | --- | --- |
| **W1-A: Scanner** | `parser.*` (6) | `src/parser.rs` | seam |
| **W1-B: Registry** | `expansion.*`, `registry.*` (14) | `src/registry.rs` | seam |
| **W1-C: Engine** | `engine.*` (6) | `src/engine.rs` | W1-A, W1-B interfaces |
| **W1-D: Config** | `config.*` (6) | `src/config.rs` | seam |
| **W1-D2: Time/format primitives** | `time.*` (3) | `src/timefmt.rs` | seam |

W1-C may start against the concrete signatures below; it compiles against W1-A/W1-B once they
land. It must not edit their files.

### W1-A `src/parser.rs`

```rust
/// Single-pass upstream `CharsReplacer` equivalent. `on_placeholder` receives the
/// **lowercased** identifier (original-case identifier is only used for literal restore)
/// and the raw params. Return `None` to restore the literal placeholder.
pub fn resolve_with<F>(text: &str, closure: Closure, on_placeholder: F) -> String
where
    F: FnMut(&str, &str) -> Option<String>;

pub fn contains_placeholders(text: &str) -> bool;
pub fn contains_bracket_placeholders(text: &str) -> bool;

pub struct RelationalMatch { pub start: usize, pub end: usize, pub identifier: String, pub params: String }
/// Upstream `%rel_...%` scan; identifier lowercased, `index <= 0` candidates skipped.
pub fn scan_relational(text: &str) -> Vec<RelationalMatch>;
```

Tests (in-file `#[cfg(test)]`): the full table in audit §3 plus `%rel_foo%` (no match),
`%rel_foo_bar%`, `%%`, unmatched openers, empty identifier, spaces before/after `_`, uppercase
identifiers, params that themselves contain `%` (not possible inside the closure).

### W1-B `src/registry.rs`

```rust
pub struct RegistryHooks {
    /// Cancellable `ExpansionRegisterEvent` equivalent (return false = cancel).
    pub before_register: Option<Arc<dyn Fn(&dyn Expansion) -> bool + Send + Sync>>,
    pub after_register: Option<Arc<dyn Fn(&dyn Expansion) + Send + Sync>>,
    pub after_unregister: Option<Arc<dyn Fn(&dyn Expansion) + Send + Sync>>,
}

pub struct PapiRegistry { /* RwLock<BTreeMap<String, Entry>> + hooks */ }
pub struct Entry { pub expansion: Arc<dyn Expansion>, pub kind: ExpansionType }

impl PapiRegistry {
    pub fn new() -> Self;
    pub fn with_hooks(hooks: RegistryHooks) -> Self;

    /// Upstream `LocalExpansionManager#register`. Applies can_register, duplicate rules,
    /// Configurable defaults (merged into `config.expansions[identifier]`), replacement,
    /// hooks, then invokes `Taskable::start`. Returns Ok(false) when a gate rejects.
    pub fn register(
        &self,
        expansion: Arc<dyn Expansion>,
        kind: ExpansionType,
        ctx: &RegistrationContext<'_>,
        config: &mut PapiConfig,
    ) -> Result<bool, PapiError>;

    pub fn unregister(&self, identifier: &str) -> bool;   // fires stop/clear/hooks
    pub fn get(&self, identifier: &str) -> Option<Arc<dyn Expansion>>;
    pub fn is_registered(&self, identifier: &str) -> bool;
    pub fn find_by_name(&self, name: &str) -> Option<Arc<dyn Expansion>>;
    pub fn identifiers(&self) -> Vec<String>;             // sorted, deduplicated
    pub fn entries(&self) -> Vec<Entry>;                  // snapshot, sorted by identifier
    pub fn unregister_all_non_persistent(&self) -> usize; // reload path
    pub fn cleanup(&self, player: &PlayerRef);            // PlayerQuit fan-out
}
```

Rules to test: external duplicate rejected; internal replacement unregisters first; `persist`
survives `unregister_all_non_persistent`; config defaults only fill missing keys and `null`
values delete; hooks can cancel; case-insensitive everywhere; unknown unregister = false.
`defaults()` keys are literal dotted paths (e.g. `ping_color.high`) stored under
`config.expansions[identifier]`; `PapiConfig::expansion_value(id, "ping_color.high")` reads them.

### W1-C `src/engine.rs`

```rust
pub struct PlaceholderEngine { /* Arc<PapiRegistry>, Arc<PapiConfig> */ }

impl PlaceholderEngine {
    pub fn new(registry: Arc<PapiRegistry>, config: Arc<PapiConfig>) -> Self;
    pub fn registry(&self) -> &Arc<PapiRegistry>;
    pub fn config(&self) -> &Arc<PapiConfig>;

    pub fn set_placeholders(&self, server: &ServerSnapshot, player: Option<&PlayerSnapshot>, text: &str) -> String;
    pub fn set_bracket_placeholders(&self, server: &ServerSnapshot, player: Option<&PlayerSnapshot>, text: &str) -> String;
    pub fn set_placeholders_list(&self, server: &ServerSnapshot, player: Option<&PlayerSnapshot>, lines: &[String]) -> Vec<String>;
    pub fn set_bracket_placeholders_list(...) -> Vec<String>;
    pub fn set_relational_placeholders(&self, server: &ServerSnapshot, one: &PlayerSnapshot, two: &PlayerSnapshot, text: &str) -> String;
    pub fn set_relational_placeholders_list(...) -> Vec<String>;

    /// Nesting entry point used by `%tab_replace_*%` / `%server_time_*%`.
    pub fn resolve_nested(&self, server: &ServerSnapshot, player: Option<&PlayerSnapshot>, text: &str) -> String;
}
```

Implementation notes:

* Build a per-call `PlaceholderContext` and a small `EngineNested<'a>` adapter implementing
  `NestedResolver` (captures engine + server) — do **not** change the seam trait.
* Relational replacement is index-tracked (collect `RelationalMatch`, rebuild once). Never
  `replace_all` over accumulated output.
* Depth budget constant `DEFAULT_MAX_NESTING_DEPTH: usize = 10`; exceeding it returns the
  unresolved text and records the miss (no panic). `PapiError::NestingDepthExceeded` is available
  for the command/dump surface.
* A `None` lookup must reproduce the literal placeholder with its original identifier casing.

Tests: end-to-end with a tiny fake expansion (`id`, `name`, `code`), nesting/cycle, list order,
relational multi-occurrence, bracket path.

### W1-D `src/config.rs`

```rust
pub enum CloudSort { Name, Author, Latest }
impl CloudSort { pub fn parse(raw: &str) -> Option<Self>; }

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigWarning(pub String);

impl PapiConfig {
    pub fn from_toml_str(text: &str) -> Result<Self, PapiError>;
    pub fn load(path: &std::path::Path) -> Result<Self, PapiError>;
    pub fn to_toml_string(&self) -> Result<String, PapiError>;
    pub fn validate(&self) -> Vec<ConfigWarning>;   // invalid date_format, bad cloud_sorting
    pub fn cloud_sort(&self) -> Option<CloudSort>;
}
```

Schema mapping: TOML `[boolean] true = "yes"` / `false = "no"` (quoted keys allowed) into
`boolean_true` / `boolean_false`; unknown keys are preserved in `expansions`/ignored with a warning,
never fatal. Invalid `date_format` keeps the value but `validate()` reports it; the time formatter
falls back at use time (upstream behaviour).

### W1-E `src/timefmt.rs`

```rust
pub struct JavaDateFormat { /* compiled pattern */ }
impl JavaDateFormat {
    pub fn new(pattern: &str) -> Result<Self, PapiError>;
    pub fn format_unix(&self, unix_secs: i64) -> String;
}

pub fn format_unix(pattern: &str, unix_secs: i64) -> Result<String, PapiError>;

pub enum TimeFormat { Days, Hours, Minutes, Seconds }
pub fn get_remaining(seconds: i64, unit: TimeFormat) -> String;   // singular component
pub fn get_time(seconds: i64) -> String;                          // "1d 2h 3m 4s", zero omitted

pub struct TimeSuffixes { pub week: String, pub day: String, pub hour: String, pub minute: String, pub second: String }
impl Default for TimeSuffixes { /* w d h m s */ }
pub fn format_time_in_seconds(seconds: i64, suffixes: &TimeSuffixes) -> String;  // weeks included
```

Support the Java `SimpleDateFormat` subset used by PAPI and its expansions: `yyyy yy MM MMM MMMM
dd HH H mm m ss s`, `EEEE`/`EEE`, quoted literals `'...'`, and `/ : , . - space` separators.
Unknown pattern letters must be rejected by `new()` rather than silently emitted.

### Wave 1 acceptance

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd /home/dark/projets/sunrise-papi
CARGO_TARGET_DIR=/srv/build/t3-target/papi cargo test
CARGO_TARGET_DIR=/srv/build/t3-target/papi cargo clippy --all-targets -- -D warnings
```

---

## Wave 2 — First-party expansions (9 parallel slices)

Depends on Wave 1 (`Expansion`, `PlaceholderContext`, `PapiConfig`, `JavaDateFormat`,
`format_time_in_seconds`, `placeholders()` metadata). All slices are pure functions over
`PlayerSnapshot` / `ServerSnapshot` / provider traits; no clock reads.

| Slice | Ledger ids | Owned file(s) |
| --- | --- | --- |
| **W2-A-0: player dispatch** | `player.identity`, `player.offline_flags`, `player.ping` | `src/expansions/player.rs` |
| **W2-A-1: player location** | `player.location` | `src/expansions/player_position.rs` |
| **W2-A-2: player vitals** | `player.vitals`, `player.state_flags`, `player.world_time` | `src/expansions/player_stats.rs` |
| **W2-A-3: player inventory** | `player.inventory`, `player.permissions_potions` | `src/expansions/player_inventory.rs` |
| **W2-B: server** | `server.*` (5) | `src/expansions/server.rs` |
| **W2-C: vault** | `vault.*` (5) | `src/expansions/vault.rs` |
| **W2-D: essentials** | `essentials.*` (7) | `src/expansions/essentials.rs` |
| **W2-E: tab bridge** | `tab.*` (3) | `src/expansions/tab.rs` |
| **W2-F: builtin wiring** | `integration.builtin_wiring` | `src/expansions/mod.rs` |

Cross-file contracts (exact, do not deviate):

```rust
// player_position.rs
pub(crate) fn resolve_position(s: &PlayerSnapshot, key: &str, config: &PapiConfig) -> Option<String>;
// player_stats.rs
pub(crate) fn resolve_stats(s: &PlayerSnapshot, key: &str, config: &PapiConfig) -> Option<String>;
// player_inventory.rs
pub(crate) fn resolve_inventory(s: &PlayerSnapshot, key: &str, config: &PapiConfig) -> Option<String>;

// expansions/mod.rs
pub struct BuiltinProviders {
    pub economy: Option<Arc<dyn EconomyProvider>>,
    pub permission: Option<Arc<dyn PermissionProvider>>,
    pub essentials: Option<Arc<dyn EssentialsProvider>>,
    pub tab: Option<Arc<dyn TabProvider>>,
}
pub fn register_builtins(
    registry: &PapiRegistry,
    config: &mut PapiConfig,
    ctx: &RegistrationContext<'_>,
    providers: BuiltinProviders,
) -> usize;
```

`player.rs` dispatches in upstream order: targeted `ping_/colored_ping_` first, then identity,
then `has_permission_`/`has_potioneffect_`, then `resolve_position` → `resolve_stats` →
`resolve_inventory`; returning `None` when all miss. `player` returns `""` for a null player only
after the targeted-ping branch, matching upstream (`PlayerExpansion.java:100-111`).

`server.rs` owns the TPS formatter (round, clamp 20, `*` marker, color thresholds, percent,
colored variants) and delegates dates to `timefmt`.

`vault.rs` holds `Option<Arc<dyn EconomyProvider>>` + `Option<Arc<dyn PermissionProvider>>`;
`can_register` succeeds when either is present; the formatting helpers are private.

`essentials.rs` implements only the verified 2.0.0 surface (no `%essentials_balance%`); indices for
baltop are 0-based and `baltop_rank` is 1-based.

`tab.rs` requests `ctx.resolve_nested(...)`; with no resolver it must return the raw inner text
instead of panicking.

Each file ships focused unit tests; `player.rs`/`server.rs` include one golden table test per group.

---

## Wave 3 — Admin surface (4 parallel slices)

Depends on Waves 1–2 for wiring but owns separate files.

| Slice | Ledger ids | Owned file |
| --- | --- | --- |
| **W3-A: commands** | `cmd.*` (9) | `src/commands.rs` |
| **W3-B: dump** | `dump.payload` | `src/dump.rs` |
| **W3-C: eCloud model** | `cloud.*` (5 todo) | `src/cloud.rs` |
| **W3-D: colour/table** | `msg.legacy_colors`, `format.tablify` | `src/msg.rs` |

```rust
// commands.rs
pub struct CommandEnv<'a> {
    pub sender: Option<&'a PlayerSnapshot>,
    pub server: &'a ServerSnapshot,
    pub permissions: &'a BTreeSet<String>,
    /// Online/offline target resolution for `parse`/`parserel` (no Bukkit here).
    pub resolve_player: &'a dyn Fn(&str) -> Option<PlayerSnapshot>,
}
pub enum CommandAction {
    Reply(Vec<String>),
    Broadcast(String),
    DispatchAsSender(String),
    Reload,
}
pub struct CommandRouter { /* Arc<PapiRegistry>, Arc<PlaceholderEngine>, RwLock<PapiConfig> */ }
impl CommandRouter {
    pub fn new(registry: Arc<PapiRegistry>, engine: Arc<PlaceholderEngine>, config: Arc<RwLock<PapiConfig>>) -> Self;
    pub fn execute(&self, env: &CommandEnv<'_>, args: &[&str]) -> Result<CommandAction, PapiError>;
    pub fn complete(&self, env: &CommandEnv<'_>, args: &[&str]) -> Vec<String>;
}
```

Permissions: `placeholderapi.<label>`; `ecloud` subcommands keep their labels but the default build
answers with an "offline catalogue" message backed by `cloud.rs` data (if any), never HTTP.
`parse`/`bcparse`/`cmdparse` share the `me|--null|<name>` target rules; `parserel` requires
two online targets through `env.resolve_player`.

```rust
// dump.rs
pub struct DumpInput<'a> {
    pub plugin_version: &'a str,
    pub expansions: Vec<(String, String, String)>, // identifier, author, version
    pub expansion_files: Vec<String>,
    pub server_version: &'a str,
    pub runtime_version: &'a str,
    pub plugins: Vec<(String, String)>,            // name, version
    pub now_unix: i64,
}
pub fn build_dump(input: &DumpInput<'_>) -> String;

// cloud.rs
pub struct CloudExpansion { name, author, latest_version, description, source_url,
                            dependency_url, last_update, placeholders, versions }
pub struct CloudCatalogue { /* BTreeMap<String, CloudExpansion> */ }
impl CloudCatalogue {
    pub fn from_json(raw: &str) -> Result<Self, PapiError>;
    pub fn to_json(&self) -> Result<String, PapiError>;
    pub fn find(&self, name: &str) -> Option<&CloudExpansion>;
    pub fn sorted(&self, sort: CloudSort) -> Vec<&CloudExpansion>;
    pub fn page(&self, page: usize, per_page: usize, sort: CloudSort) -> Vec<&CloudExpansion>;
    pub fn installed(&self, registry: &PapiRegistry) -> Vec<&CloudExpansion>;
    pub fn update_count(&self, registry: &PapiRegistry) -> usize;
}
pub trait CloudFetcher: Send + Sync { fn fetch(&self) -> Result<String, PapiError>; }

// msg.rs
pub fn translate_alternate_color_codes(input: &str) -> String;
pub fn strip_color(input: &str) -> String;
pub enum Align { Left, Right }
pub fn tablify(align: Align, rows: &[Vec<String>]) -> Option<Vec<String>>;
```

No HTTP anywhere in this crate; `CloudFetcher` exists so a future host binary can plug a client in.

---

## Wave 4 — Integration (2 slices + lead edits)

| Slice | Owned files |
| --- | --- |
| **W4-A: adapters** (`integration.sunrise_{tab,vault,essentials}`) | `src/adapters/{vault,essentials,tab}.rs`, `src/adapters/mod.rs` |
| **W4-B: facade + e2e** | `src/facade.rs`, `tests/parity.rs` |
| **lead**: `src/lib.rs`, `Cargo.toml` | add `mod` declarations and optional path deps / features |

Feature flags: `vault = ["dep:sunrise-vault"]`, `essentials = ["dep:sunrise-essentials",
"vault"]`, `tab = []` (tab adapter only needs the trait impl; wiring into `sunrise-tab` lives in
that crate). Default features: none. The default build stays `serde + thiserror + toml`.

Facade:

```rust
pub struct Papi {
    pub registry: Arc<PapiRegistry>,
    pub engine: Arc<PlaceholderEngine>,
    pub config: Arc<RwLock<PapiConfig>>,
}
impl Papi {
    pub fn boot(config: PapiConfig, ctx: &RegistrationContext<'_>, providers: BuiltinProviders) -> Self;
    pub fn render(&self, server: &ServerSnapshot, player: Option<&PlayerSnapshot>, text: &str) -> String;
    pub fn render_bracket(...) -> String;
    pub fn render_relational(...) -> String;
}
```

`tests/parity.rs` is table-driven from the audit: every parser quirk, every expansion key group,
registry lifecycle, command outputs, cloud sort/page/cache round-trip, and a "no-network" compile
guarantee (no HTTP dependency in the default feature set).

---

## Sequencing and parallel fan-out

1. **Now:** Wave 0 is landed and `cargo check` is green.
2. **Wave 1 wave:** launch W1-A…W1-E in parallel (5 lanes, disjoint files). W1-C is the only lane
   that needs to read W1-A/B; it can compile against the signatures above and land last.
3. **Wave 2 wave:** after Wave 1 compiles, launch the nine W2 lanes. W2-A-1/A-2/A-3 are pure
   `PlayerSnapshot` mappings; W2-A-0 depends on their signatures only.
4. **Wave 3 wave:** parallel with Wave 2 (separate files, depends only on Wave 1 types).
5. **Wave 4:** lead adds module decls/features, then W4-A and W4-B run in parallel.

Suggested lanes per fan-out wave: 5 (W1), 9 (W2), 4 (W3), 2 (W4). Every lane ends with
`cargo test` green for its own file and no edits outside ownership.

---

## Build & check convention (pc-fixe)

```bash
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR=/srv/build/t3-target/papi
cd /home/dark/projets/sunrise-papi
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
```

Disk note: `/` has ~1.3 GB free and `/srv/build` ~5 GB; a clean `check` of this crate uses ~40 MB.
Do not run workspace-wide builds from `/home/dark/projets/sunrise-main` on this host.

---

## Definition of done

- Ledger coverage: 100% of non-`platform` rows `done` (or documented `partial` with a reason).
- `cargo test` includes the full parser quirk table, registry lifecycle table, and per-expansion
  golden tables copied from the audit.
- No `unsafe`, no HTTP, no JVM concepts leaking into public types.
- Default build has zero optional dependencies; `cargo tree | grep -E "reqwest|tokio|regex"` is
  empty.
- `cargo clippy --all-targets -- -D warnings` clean.
- README-level doc comment lists the deliberate divergences (audit §13).

## Out of scope

- Jar discovery, class loading, Bukkit listeners, Bukkit events, Folia/Paper schedulers.
- Paste-service dump upload, eCloud HTTP fetch/download, malware hash screening.
- MiniMessage / hex colour parsing (owned by `sunrise-tab`'s formatter).
- A network client for eCloud (trait only).
- Re-implementing `sunrise-permissions`; `PermissionProvider` is the boundary.
