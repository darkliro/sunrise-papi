//! `sunrise-plugin-sdk` v3.3.0 host binding for the placeholder engine.

use std::collections::BTreeSet;
use std::sync::Arc;

use sunrise_plugin_sdk::prelude::{
    ArgSpec, ArgumentType, CommandContext, CommandResult, CommandSpec, Plugin, PluginContext,
    PluginMeta, SdkResult,
};

use crate::engine::PlaceholderEngine;
use crate::expansions::{BuiltinProviders, register_builtins};
use crate::registry::PapiRegistry;
use crate::{PapiConfig, PlayerSnapshot, RegistrationContext, ServerSnapshot};

/// Expansion registry, configuration and resolution engine installed as a shared service.
#[derive(Clone)]
pub struct PapiService {
    registry: Arc<PapiRegistry>,
    config: Arc<PapiConfig>,
    engine: Arc<PlaceholderEngine>,
}

impl Default for PapiService {
    fn default() -> Self {
        Self::new()
    }
}

impl PapiService {
    pub fn new() -> Self {
        let registry = Arc::new(PapiRegistry::new());
        let mut config = PapiConfig::default();
        let enabled = BTreeSet::new();
        let context = RegistrationContext {
            enabled_plugins: &enabled,
            server_version: env!("CARGO_PKG_VERSION"),
        };
        register_builtins(
            &registry,
            &mut config,
            &context,
            BuiltinProviders::default(),
        );
        let config = Arc::new(config);
        let engine = Arc::new(PlaceholderEngine::new(
            Arc::clone(&registry),
            Arc::clone(&config),
        ));
        Self {
            registry,
            config,
            engine,
        }
    }

    pub fn registry(&self) -> &Arc<PapiRegistry> {
        &self.registry
    }

    pub fn config(&self) -> &Arc<PapiConfig> {
        &self.config
    }

    /// Resolve percent placeholders with the shared engine.
    pub fn resolve(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
    ) -> String {
        self.engine.set_placeholders(server, player, text)
    }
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
            meta: PluginMeta::new(Self::NAME, env!("CARGO_PKG_VERSION")),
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
        .usage("/papi <list|info|parse> [arguments]")
        .arg(ArgSpec::optional("action").with_suggestions(["list", "info", "parse"]))
        .arg(ArgSpec::optional("arguments").with_type(ArgumentType::GreedyString));

    ctx.register_command(
        spec,
        Box::new(move |command, _server, _sink| handle_command(&service, command)),
    )
}

fn handle_command(service: &PapiService, command: &CommandContext<'_>) -> CommandResult {
    let action = command.args.first().map(|value| value.to_ascii_lowercase());

    match action.as_deref() {
        None | Some("list") => CommandResult::Ok(Some(list_expansions(service))),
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
        Some("parse") => {
            let text = command.args.get(1..).unwrap_or_default().join(" ");
            if text.is_empty() {
                return CommandResult::Usage("/papi parse <text>".to_owned());
            }
            let resolved = service.resolve(&ServerSnapshot::default(), None, &text);
            CommandResult::Ok(Some(resolved))
        }
        Some(other) => CommandResult::Usage(format!(
            "unknown /papi subcommand '{other}' (expected list, info or parse)"
        )),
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
