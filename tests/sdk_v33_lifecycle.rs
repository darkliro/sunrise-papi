//! End-to-end lifecycle test for `sunrise-papi` as an SDK v3.3.0 plugin.

use sunrise_papi::sdk_plugin::{PapiPlugin, PapiService};
use sunrise_plugin_sdk::actor::{CommandActor, VecMessageSink};
use sunrise_plugin_sdk::error::SdkResult;
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::manager::{PluginManager, PluginState};
use sunrise_plugin_sdk::plugin::CommandResult;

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

fn console_message(host: &mut LiveServerHost, line: &str) -> String {
    let actor = CommandActor::console();
    let (result, _) = dispatch(host, &actor, line);
    match result {
        Ok(CommandResult::Ok(Some(message))) => message,
        other => panic!("{line} did not return a message: {other:?}"),
    }
}

#[test]
fn papi_plugin_boots_serves_commands_and_tears_down() -> SdkResult<()> {
    let mut manager = PluginManager::new();
    manager.register(Box::new(PapiPlugin::new()))?;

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
