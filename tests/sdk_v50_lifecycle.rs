//! End-to-end lifecycle test for `sunrise-papi` as an SDK v5.0 plugin.

use std::sync::Arc;

use sunrise_papi::sdk_plugin::{PapiPlugin, PapiService};
use sunrise_plugin_sdk::actor::{CommandActor, VecMessageSink};
use sunrise_plugin_sdk::error::SdkResult;
use sunrise_plugin_sdk::identity::{PlayerId, PlayerRef};
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::manager::{Plugin, PluginManager, PluginState};
use sunrise_plugin_sdk::player::MockPlayer;
use sunrise_plugin_sdk::plugin::CommandResult;
use sunrise_plugin_sdk::prelude::{ApiVersion, Component, Location, ServerStatus, WorldId};

fn dispatch(
    host: &mut LiveServerHost,
    actor: &CommandActor,
    line: &str,
) -> (SdkResult<CommandResult>, Vec<String>) {
    let dispatcher = std::mem::take(host.commands_mut());
    let mut sink = VecMessageSink::new();
    let result = dispatcher.dispatch(actor, host, line, &mut sink);
    *host.commands_mut() = dispatcher;
    (result, sink.messages().to_vec())
}

fn message(host: &mut LiveServerHost, actor: &CommandActor, line: &str) -> String {
    let (result, _) = dispatch(host, actor, line);
    match result {
        Ok(CommandResult::Ok(Some(message))) => message,
        other => panic!("{line} did not return a message: {other:?}"),
    }
}

fn console_message(host: &mut LiveServerHost, line: &str) -> String {
    message(host, &CommandActor::console(), line)
}

fn player_actor(id: PlayerId, name: &str) -> CommandActor {
    CommandActor::player(PlayerRef::new(id, name), None)
}

#[test]
fn papi_plugin_boots_serves_commands_and_tears_down() -> SdkResult<()> {
    let plugin = PapiPlugin::new();
    assert_eq!(plugin.meta().api_version, Some(ApiVersion::new(8, 0)));

    let mut manager = PluginManager::new();
    manager.register(Box::new(plugin))?;

    let mut host = LiveServerHost::new();
    assert_eq!(manager.enable_all(&mut host)?, vec![PapiPlugin::NAME]);
    assert_eq!(manager.state(PapiPlugin::NAME), Some(&PluginState::Enabled));

    let service = host.services().require::<PapiService>()?;
    assert!(service.registry().is_registered("player"));
    assert!(service.registry().is_registered("server"));
    assert_eq!(host.commands().command_count(), 1);

    let list = console_message(&mut host, "/papi list");
    assert!(list.contains("sunrise-papi expansions (2)"), "{list}");
    assert!(list.contains("player"), "{list}");
    assert!(list.contains("server"), "{list}");

    let info = console_message(&mut host, "/papi info player");
    assert!(info.contains("player"), "{info}");
    assert!(info.contains("Sunrise"), "{info}");

    let parsed = console_message(&mut host, "/papi parse online=%server_online%");
    assert_eq!(parsed, "online=0");

    let alias = console_message(&mut host, "/placeholderapi parse %server_max_players%");
    assert_eq!(alias, "0");

    let version = console_message(&mut host, "/papi version");
    assert!(version.contains("sunrise-papi"), "{version}");
    assert!(version.contains("sunrise-plugin-sdk 8.0"), "{version}");

    let help = console_message(&mut host, "/papi help");
    assert!(help.contains("/papi reload"), "{help}");
    assert!(help.contains("/papi bcparse"), "{help}");

    manager.disable_all(&mut host)?;
    assert_eq!(
        manager.state(PapiPlugin::NAME),
        Some(&PluginState::Disabled)
    );
    assert!(host.services().is_empty());
    assert!(host.services().get::<PapiService>().is_none());
    assert_eq!(host.commands().command_count(), 0);
    assert_eq!(host.event_bus().listener_count(), 0);
    assert!(host.folia().folia_handle().is_empty());
    assert!(!service.registry().is_registered("player"));
    assert!(!service.registry().is_registered("server"));
    Ok(())
}

#[test]
fn papi_resolves_live_player_and_server_state() -> SdkResult<()> {
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;

    let mut host = LiveServerHost::new();
    manager.enable_all(&mut host)?;

    let id = PlayerId::from_bytes([1; 16]);
    let world = WorldId::new("world")?;
    host.server_mut().add_player(MockPlayer::new(
        id,
        "Steve",
        Location::at(world.clone(), 1.0, 64.0, 2.0),
    ));
    let actor = player_actor(id, "Steve");

    assert_eq!(
        message(&mut host, &actor, "/papi parse %player_name%"),
        "Steve"
    );
    assert_eq!(
        message(&mut host, &actor, "/papi parse %player_uuid%"),
        id.to_string()
    );
    assert_eq!(
        message(&mut host, &actor, "/papi parse %player_world%"),
        "world"
    );
    assert_eq!(
        message(&mut host, &actor, "/papi parse %player_health%"),
        "20.0"
    );
    assert_eq!(
        message(&mut host, &actor, "/papi parse %player_food_level%"),
        "20"
    );
    assert_eq!(
        message(&mut host, &actor, "/papi parse %server_online%"),
        "1"
    );

    // Console can target an online player by name; `--null` drops the player context.
    let console = CommandActor::console();
    assert_eq!(
        message(&mut host, &console, "/papi parse Steve %player_name%"),
        "Steve"
    );
    assert_eq!(
        message(&mut host, &console, "/papi parse --null %player_name%"),
        ""
    );

    let owner = host.service_owner("papi-tests");
    host.services_mut().register(
        owner,
        Arc::new(ServerStatus {
            tps: [19.5, 19.0, 18.5],
            mspt: 10.0,
            max_players: 100,
            online_players: 1,
            motd: Component::text("Sunrise"),
        }),
    )?;
    assert_eq!(
        message(&mut host, &console, "/papi parse %server_tps_1%"),
        "19.5"
    );
    assert_eq!(
        message(&mut host, &console, "/papi parse %server_max_players%"),
        "100"
    );
    Ok(())
}

#[test]
fn papi_bcparse_broadcasts_and_reload_rebuilds() -> SdkResult<()> {
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;

    let mut host = LiveServerHost::new();
    manager.enable_all(&mut host)?;

    let id = PlayerId::from_bytes([2; 16]);
    let world = WorldId::new("overworld")?;
    host.server_mut().add_player(MockPlayer::new(
        id,
        "Alex",
        Location::at(world, 0.0, 70.0, 0.0),
    ));

    let console = CommandActor::console();
    let (result, _) = dispatch(&mut host, &console, "/papi bcparse Alex %player_name%");
    assert_eq!(result?, CommandResult::Ok(None));
    let broadcast = host
        .server()
        .broadcasts()
        .last()
        .map(Component::to_plain_text)
        .unwrap_or_default();
    assert_eq!(broadcast, "Alex");

    let reload = console_message(&mut host, "/papi reload");
    assert!(reload.contains("reloaded 2 expansions"), "{reload}");

    let service = host.services().require::<PapiService>()?;
    assert!(service.registry().is_registered("player"));
    assert!(service.registry().is_registered("server"));
    assert_eq!(
        message(&mut host, &console, "/papi parse %server_online%"),
        "1"
    );

    manager.disable_all(&mut host)?;
    assert!(host.services().is_empty());
    assert_eq!(host.commands().command_count(), 0);
    assert_eq!(host.event_bus().listener_count(), 0);
    assert!(host.folia().folia_handle().is_empty());
    assert!(!service.registry().is_registered("player"));
    assert!(!service.registry().is_registered("server"));
    Ok(())
}

#[test]
fn papi_plugin_can_be_enabled_again_after_disable() -> SdkResult<()> {
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;

    let mut host = LiveServerHost::new();
    manager.enable_all(&mut host)?;
    manager.disable_all(&mut host)?;

    assert_eq!(manager.enable_all(&mut host)?, vec![PapiPlugin::NAME]);
    let service = host.services().require::<PapiService>()?;
    assert!(service.registry().is_registered("server"));
    assert_eq!(host.commands().command_count(), 1);

    let parsed = console_message(&mut host, "/papi parse %server_online%");
    assert_eq!(parsed, "0");
    Ok(())
}

struct FixedEconomy;

impl sunrise_plugin_sdk::world_services::EconomyProvider for FixedEconomy {
    fn currency_name(&self) -> &str {
        "coins"
    }

    fn balance(&self, _player: PlayerId) -> f64 {
        42.0
    }

    fn deposit(&self, _player: PlayerId, amount: f64) -> SdkResult<f64> {
        Ok(amount)
    }

    fn withdraw(&self, _player: PlayerId, amount: f64) -> SdkResult<f64> {
        Ok(amount)
    }

    fn has(&self, _player: PlayerId, amount: f64) -> bool {
        amount <= 42.0
    }
}

#[test]
fn discovers_sdk_services_and_publishes_placeholder_resolver() -> SdkResult<()> {
    let world = WorldId::new("overworld")?;
    let player = PlayerId::new(7);
    let spawn = Location::at(world, 0.0, 64.0, 0.0);
    let mut host = LiveServerHost::new();
    host.server_mut()
        .add_player(MockPlayer::new(player, "Steve", spawn));
    let owner = host.service_owner("papi-tests");
    let economy: Arc<dyn sunrise_plugin_sdk::world_services::EconomyProvider> =
        Arc::new(FixedEconomy);
    host.services_mut().register(owner, Arc::new(economy))?;

    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;
    manager.enable_all(&mut host)?;

    let list = console_message(&mut host, "/papi list");
    assert!(list.contains("vault"), "{list}");
    let actor = player_actor(player, "Steve");
    assert_eq!(
        message(&mut host, &actor, "/papi parse %vault_eco_balance%"),
        "42.00"
    );

    let resolver = host
        .services()
        .require::<Arc<dyn sunrise_plugin_sdk::world_services::PlaceholderResolver>>()?;
    assert_eq!(
        resolver.resolve(Some(PlayerId::new(7)), "%player_uuid%"),
        "00000000-0000-0000-0000-000000000007"
    );
    Ok(())
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "sunrise-papi-{name}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn papi_resolver_uses_live_server_and_player_snapshots() -> SdkResult<()> {
    use sunrise_plugin_sdk::event::dispatch_event_observe;
    use sunrise_plugin_sdk::events::player::PlayerJoinEvent;
    use sunrise_plugin_sdk::world_services::PlaceholderResolver;

    let dir = temp_dir("live");
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;
    let mut host = LiveServerHost::new();
    host.server_mut().set_data_dir(&dir);

    let world = WorldId::new("world")?;
    let nether = WorldId::new("nether")?;
    let steve = PlayerId::from_bytes([3; 16]);
    let alex = PlayerId::from_bytes([4; 16]);
    let dana = PlayerId::from_bytes([5; 16]);
    host.server_mut().add_player(MockPlayer::new(
        steve,
        "Steve",
        Location::at(world.clone(), 1.0, 64.0, 2.0),
    ));
    host.server_mut().add_player(MockPlayer::new(
        alex,
        "Alex",
        Location::at(world, 3.0, 70.0, 4.0),
    ));
    let owner = host.service_owner("papi-tests");
    host.services_mut().register(
        owner,
        Arc::new(ServerStatus {
            tps: [20.0, 20.0, 20.0],
            mspt: 5.0,
            max_players: 100,
            online_players: 2,
            motd: Component::text("Sunrise"),
        }),
    )?;

    manager.enable_all(&mut host)?;
    let resolver = host.services().require::<Arc<dyn PlaceholderResolver>>()?;

    assert_eq!(resolver.resolve(Some(steve), "%player_name%"), "Steve");
    assert_eq!(resolver.resolve(Some(steve), "%player_world%"), "world");
    assert_eq!(resolver.resolve(None, "%server_online%"), "2");
    assert_eq!(resolver.resolve(None, "%server_max_players%"), "100");
    assert_eq!(
        resolver.resolve(Some(steve), "%player_uuid%"),
        steve.to_string()
    );

    host.server_mut().add_player(MockPlayer::new(
        dana,
        "Dana",
        Location::at(nether, 0.0, 64.0, 0.0),
    ));
    let mut join = PlayerJoinEvent {
        player: dana,
        join_message: None,
    };
    dispatch_event_observe(&mut host, &mut join)?;
    assert_eq!(resolver.resolve(None, "%server_online%"), "3");
    assert_eq!(resolver.resolve(Some(dana), "%player_name%"), "Dana");
    assert_eq!(resolver.resolve(Some(dana), "%player_world%"), "nether");

    manager.disable_all(&mut host)?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn papi_persists_config_and_reloads_it_from_disk() -> SdkResult<()> {
    use sunrise_papi::PapiConfig;

    let dir = temp_dir("config");
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;
    let mut host = LiveServerHost::new();
    host.server_mut().set_data_dir(&dir);
    manager.enable_all(&mut host)?;

    let path = dir.join("sunrise-papi").join("config.toml");
    assert!(
        path.is_file(),
        "default config was not written to {}",
        path.display()
    );
    let service = host.services().require::<PapiService>()?;
    let mut custom = (*service.config()).clone();
    custom.cloud_sorting = "author".to_string();
    custom.debug = true;
    custom.boolean_true = "yes".to_string();
    std::fs::write(&path, custom.to_toml_string().unwrap()).unwrap();

    let reload = console_message(&mut host, "/papi reload");
    assert!(reload.contains("reloaded"), "{reload}");
    let reloaded = host.services().require::<PapiService>()?.config();
    assert_eq!(reloaded.cloud_sorting, "author");
    assert!(reloaded.debug);
    assert_eq!(reloaded.boolean_true, "yes");

    let service = host.services().require::<PapiService>()?;
    let updated = service
        .update_config(|config| {
            config.boolean_false = "off".to_string();
        })
        .unwrap();
    assert_eq!(updated.boolean_false, "off");
    assert_eq!(PapiConfig::load(&path).unwrap().boolean_false, "off");

    manager.disable_all(&mut host)?;
    manager.enable_all(&mut host)?;
    let rebooted = host.services().require::<PapiService>()?.config();
    assert_eq!(rebooted.cloud_sorting, "author");
    assert!(rebooted.debug);
    assert_eq!(rebooted.boolean_true, "yes");
    assert_eq!(rebooted.boolean_false, "off");

    manager.disable_all(&mut host)?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
