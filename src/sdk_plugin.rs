//! `sunrise-plugin-sdk` v3.3.0 host binding for the placeholder engine.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock, RwLockReadGuard};

use sunrise_plugin_sdk::plugin::ServiceRegistry;
use sunrise_plugin_sdk::prelude::{
    ApiVersion, ArgSpec, ArgumentType, Attribute, CURRENT_API_VERSION, CommandContext,
    CommandResult, CommandSpec, Component, Player, PlayerId as SdkPlayerId, Plugin, PluginContext,
    PluginMeta, SdkResult, ServerContext, ServerStatus,
};
use sunrise_plugin_sdk::world_services::PlaceholderResolver;

use crate::bridge::SdkEconomyProvider;
use crate::engine::PlaceholderEngine;
use crate::expansions::{BuiltinProviders, register_builtins};
use crate::registry::PapiRegistry;
use crate::{PapiConfig, PlayerSnapshot, Position, RegistrationContext, ServerSnapshot};

const SERVER_NAME: &str = "Sunrise";
const SERVER_VARIANT: &str = "sunrise";
const MAX_HEALTH_FALLBACK: f64 = 20.0;

struct ServiceState {
    config: Arc<PapiConfig>,
    engine: Arc<PlaceholderEngine>,
}

/// Expansion registry, configuration and resolution engine installed as a shared service.
pub struct PapiService {
    registry: Arc<PapiRegistry>,
    state: RwLock<ServiceState>,
}

impl Default for PapiService {
    fn default() -> Self {
        Self::new()
    }
}

impl PapiService {
    pub fn new() -> Self {
        let registry = Arc::new(PapiRegistry::new());
        let (config, engine) = build_state(&registry, BuiltinProviders::default());
        Self {
            registry,
            state: RwLock::new(ServiceState { config, engine }),
        }
    }

    pub fn registry(&self) -> &Arc<PapiRegistry> {
        &self.registry
    }

    pub fn config(&self) -> Arc<PapiConfig> {
        Arc::clone(&self.read_state().config)
    }

    fn read_state(&self) -> RwLockReadGuard<'_, ServiceState> {
        match self.state.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Resolve percent placeholders with the shared engine.
    pub fn resolve(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
    ) -> String {
        self.read_state()
            .engine
            .set_placeholders(server, player, text)
    }

    /// Rebuild the built-in expansions and engine; returns how many are registered.
    pub fn reload(&self) -> usize {
        self.reload_with_providers(BuiltinProviders::default())
    }

    /// Rebuild using providers discovered from the host service registry.
    pub fn reload_with_providers(&self, providers: BuiltinProviders) -> usize {
        self.registry.unregister_all_non_persistent();
        let (config, engine) = build_state(&self.registry, providers);
        let mut state = match self.state.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *state = ServiceState { config, engine };
        self.registry.identifiers().len()
    }
}

/// Discovers host services that back PAPI's built-in expansions.
pub fn providers_from(services: &ServiceRegistry) -> BuiltinProviders {
    let mut providers = BuiltinProviders::default();
    if let Some(economy) =
        services.get::<Arc<dyn sunrise_plugin_sdk::world_services::EconomyProvider>>()
    {
        providers.economy = Some(Arc::new(SdkEconomyProvider(economy.as_ref().clone())));
    }
    providers
}

/// `PlaceholderResolver` backed by this plugin's engine, so peer plugins can resolve `%...%`.
struct PapiResolver {
    service: Arc<PapiService>,
}

impl PlaceholderResolver for PapiResolver {
    fn resolve(&self, player: Option<SdkPlayerId>, input: &str) -> String {
        let server = ServerSnapshot::default();
        let snapshot = player.map(player_snapshot_from_id);
        self.service.resolve(&server, snapshot.as_ref(), input)
    }
}

fn player_snapshot_from_id(id: SdkPlayerId) -> PlayerSnapshot {
    let raw = id.as_u128();
    PlayerSnapshot {
        id: raw,
        uuid: canonical_uuid(raw),
        ..PlayerSnapshot::default()
    }
}

fn canonical_uuid(raw: u128) -> String {
    let hex = format!("{raw:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn build_state(
    registry: &Arc<PapiRegistry>,
    providers: BuiltinProviders,
) -> (Arc<PapiConfig>, Arc<PlaceholderEngine>) {
    let mut config = PapiConfig::default();
    let enabled = BTreeSet::new();
    let context = RegistrationContext {
        enabled_plugins: &enabled,
        server_version: env!("CARGO_PKG_VERSION"),
    };
    register_builtins(registry, &mut config, &context, providers);
    let config = Arc::new(config);
    let engine = Arc::new(PlaceholderEngine::new(
        Arc::clone(registry),
        Arc::clone(&config),
    ));
    (config, engine)
}

/// First-party PlaceholderAPI plugin; owns the engine service and the `/papi` command.
pub struct PapiPlugin {
    meta: PluginMeta,
    service: Arc<PapiService>,
}

impl Default for PapiPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PapiPlugin {
    pub const NAME: &'static str = "sunrise-papi";

    pub fn new() -> Self {
        Self {
            meta: PluginMeta::new(Self::NAME, env!("CARGO_PKG_VERSION"))
                .with_api_version(ApiVersion::new(3, 5)),
            service: Arc::new(PapiService::new()),
        }
    }

    pub fn service(&self) -> Arc<PapiService> {
        Arc::clone(&self.service)
    }
}

impl Plugin for PapiPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        // Re-enable after a disable rebuilds the built-ins torn down in `on_disable`.
        if self.service.registry().identifiers().is_empty() {
            self.service = Arc::new(PapiService::new());
        }
        ctx.register_service(Arc::clone(&self.service))?;
        let providers = providers_from(ctx.server().services());
        self.service.reload_with_providers(providers);
        let resolver: Arc<dyn PlaceholderResolver> = Arc::new(PapiResolver {
            service: Arc::clone(&self.service),
        });
        if let Err(error) = ctx.register_service(Arc::new(resolver)) {
            ctx.logger().warn(
                Self::NAME,
                &format!("placeholder resolver service not registered: {error}"),
            );
        }
        register_commands(ctx, Arc::clone(&self.service))
    }

    fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        self.service.registry().unregister_all_non_persistent();
        Ok(())
    }
}

fn register_commands(ctx: &mut PluginContext<'_>, service: Arc<PapiService>) -> SdkResult<()> {
    let spec = CommandSpec::new("papi")
        .alias("placeholderapi")
        .description("Inspect and resolve PlaceholderAPI placeholders")
        .usage("/papi <list|info|parse|bcparse|reload|version|help> [arguments]")
        .arg(ArgSpec::optional("action").with_suggestions([
            "list", "info", "parse", "bcparse", "reload", "version", "help",
        ]))
        .arg(ArgSpec::optional("arguments").with_type(ArgumentType::GreedyString));

    ctx.register_command(
        spec,
        Box::new(move |command, server, _sink| handle_command(&service, command, server)),
    )
}

fn handle_command(
    service: &PapiService,
    command: &CommandContext<'_>,
    server: &mut dyn ServerContext,
) -> CommandResult {
    let action = command.args.first().map(|value| value.to_ascii_lowercase());

    match action.as_deref() {
        None | Some("list") => CommandResult::Ok(Some(list_expansions(service))),
        Some("help") => CommandResult::Ok(Some(help_text())),
        Some("version") => CommandResult::Ok(Some(format!(
            "sunrise-papi {} (sunrise-plugin-sdk {}.{})",
            env!("CARGO_PKG_VERSION"),
            CURRENT_API_VERSION.major,
            CURRENT_API_VERSION.minor,
        ))),
        Some("reload") => CommandResult::Ok(Some(format!(
            "sunrise-papi: reloaded {} expansions",
            service.reload_with_providers(providers_from(server.services()))
        ))),
        Some("info") => {
            let Some(identifier) = command.args.get(1) else {
                return CommandResult::Usage("/papi info <identifier>".to_owned());
            };
            let Some(expansion) = service.registry().get(identifier) else {
                return CommandResult::Error(format!("unknown expansion '{identifier}'"));
            };
            CommandResult::Ok(Some(format!(
                "{} ({}) by {} v{} - {} placeholders",
                expansion.name(),
                expansion.identifier(),
                expansion.author(),
                expansion.version(),
                expansion.placeholders().len(),
            )))
        }
        Some("parse") => match resolve_request(service, command, server) {
            Ok(resolved) => CommandResult::Ok(Some(resolved)),
            Err(result) => result,
        },
        Some("bcparse") => match resolve_request(service, command, server) {
            Ok(resolved) => {
                server.broadcast(&Component::text(resolved));
                CommandResult::Ok(None)
            }
            Err(result) => result,
        },
        Some(other) => CommandResult::Usage(format!(
            "unknown /papi subcommand '{other}' (expected list, info, parse, bcparse, reload, version or help)"
        )),
    }
}

fn resolve_request(
    service: &PapiService,
    command: &CommandContext<'_>,
    server: &mut dyn ServerContext,
) -> Result<String, CommandResult> {
    let mut args = command.args.get(1..).unwrap_or_default();
    if args.is_empty() {
        return Err(usage_for());
    }

    let mut target = command.actor.player_id();
    if let Some(first) = args.first() {
        if first.eq_ignore_ascii_case("--null") {
            target = None;
            args = &args[1..];
        } else if first.eq_ignore_ascii_case("me") {
            target = command.actor.player_id();
            args = &args[1..];
        } else if args.len() > 1
            && let Some(id) = server.player_by_name(first)
        {
            target = Some(id);
            args = &args[1..];
        }
    }

    if args.is_empty() {
        return Err(usage_for());
    }

    let text = args.join(" ");
    let server_snapshot = server_snapshot(server);
    let player = target.and_then(|id| player_snapshot(server, id));

    Ok(service.resolve(&server_snapshot, player.as_ref(), &text))
}

fn usage_for() -> CommandResult {
    CommandResult::Usage("/papi <parse|bcparse> [player|me|--null] <text>".to_owned())
}

fn server_snapshot(server: &dyn ServerContext) -> ServerSnapshot {
    let mut snapshot = ServerSnapshot {
        name: SERVER_NAME.to_owned(),
        variant: SERVER_VARIANT.to_owned(),
        online: server.online_players().len(),
        ..ServerSnapshot::default()
    };

    if let Some(status) = server.services().get::<ServerStatus>() {
        snapshot.tps = status.tps;
        snapshot.max_players = usize::try_from(status.max_players).unwrap_or(snapshot.max_players);
    }

    snapshot
}

fn player_snapshot(server: &mut dyn ServerContext, id: SdkPlayerId) -> Option<PlayerSnapshot> {
    let mut snapshot = None;
    server.with_player(id, &mut |player| {
        snapshot = Some(project_player(player));
    });
    snapshot
}

fn project_player(player: &dyn Player) -> PlayerSnapshot {
    let location = player.location();
    let world = location.world.as_str().to_owned();
    let max_health = player
        .attribute(Attribute::MaxHealth)
        .map_or(MAX_HEALTH_FALLBACK, |instance| instance.value());

    PlayerSnapshot {
        id: player.id().as_u128(),
        name: player.name().to_owned(),
        display_name: player
            .player_list_name()
            .map(Component::to_plain_text)
            .unwrap_or_else(|| player.name().to_owned()),
        uuid: player.id().to_string(),
        online: player.is_online(),
        has_played_before: true,
        op: player.is_op(),
        server: SERVER_NAME.to_owned(),
        world: world.clone(),
        position: Position {
            world,
            x: location.x,
            y: location.y,
            z: location.z,
            yaw: location.yaw,
            pitch: location.pitch,
        },
        gamemode: player.game_mode().as_str().to_owned(),
        health: f64::from(player.health()),
        max_health,
        food_level: i32::from(player.food_level()),
        level: i32::try_from(player.exp_level()).unwrap_or(i32::MAX),
        exp: f64::from(player.exp_progress()),
        total_exp: i64::from(player.total_experience()),
        ping_ms: i32::try_from(player.ping_ms()).unwrap_or(i32::MAX),
        allow_flight: player.allow_flight(),
        fly_speed: player.fly_speed(),
        walk_speed: player.walk_speed(),
        ..PlayerSnapshot::default()
    }
}

fn list_expansions(service: &PapiService) -> String {
    let identifiers = service.registry().identifiers();
    if identifiers.is_empty() {
        return "sunrise-papi: no expansions registered".to_owned();
    }
    format!(
        "sunrise-papi expansions ({}): {}",
        identifiers.len(),
        identifiers.join(", ")
    )
}

fn help_text() -> String {
    [
        "sunrise-papi commands:",
        "/papi list - list registered expansions",
        "/papi info <identifier> - show expansion details",
        "/papi parse [player|me|--null] <text> - resolve percent placeholders",
        "/papi bcparse [player|me|--null] <text> - broadcast resolved percent placeholders",
        "/papi reload - rebuild built-in expansions",
        "/papi version - show plugin and SDK versions",
        "/papi help - show this help",
    ]
    .join("\n")
}
