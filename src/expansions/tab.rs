//! `tab` bridge expansion (`persist = true`, `replace_*`, `placeholder_*`).

use std::sync::{Arc, LazyLock};

use crate::bridge::TabProvider;
use crate::{Expansion, PlaceholderContext, PlayerSnapshot};

static PLACEHOLDERS: LazyLock<Vec<String>> = LazyLock::new(|| {
    [
        "tabprefix",
        "tabsuffix",
        "tagprefix",
        "tagsuffix",
        "customtabname",
        "tabprefix_raw",
        "tabsuffix_raw",
        "tagprefix_raw",
        "tagsuffix_raw",
        "customtabname_raw",
        "scoreboard_name",
        "scoreboard_visible",
        "bossbar_visible",
        "nametag_visibility",
        "replace_",
        "placeholder_",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
});

pub struct TabExpansion {
    provider: Arc<dyn TabProvider>,
}

impl TabExpansion {
    pub fn new(provider: Arc<dyn TabProvider>) -> Self {
        Self { provider }
    }
}

impl Expansion for TabExpansion {
    fn identifier(&self) -> &str {
        "tab"
    }

    fn author(&self) -> &str {
        "Sunrise"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn placeholders(&self) -> &[String] {
        &PLACEHOLDERS
    }

    fn persist(&self) -> bool {
        true
    }

    fn on_request(&self, context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
        if let Some(inner) = params.strip_prefix("replace_") {
            let player = context.player?;
            return Some(self.replace(context, player, inner));
        }

        if let Some(placeholder) = params.strip_prefix("placeholder_") {
            let player = context.player?;
            return Some(self.provider.resolve_placeholder(player, None, placeholder));
        }

        let player = context.player?;
        let (key, raw) = match params.strip_suffix("_raw") {
            Some(key) => (key, true),
            None => (params, false),
        };
        let value = self.provider.expansion_value(player, key)?;

        if raw {
            Some(value)
        } else {
            Some(context.resolve_nested(&value))
        }
    }

    fn on_relational(
        &self,
        one: &PlayerSnapshot,
        two: &PlayerSnapshot,
        params: &str,
    ) -> Option<String> {
        if let Some(inner) = params.strip_prefix("replace_") {
            return Some(self.provider.resolve_placeholder(one, Some(two), inner));
        }
        if let Some(placeholder) = params.strip_prefix("placeholder_") {
            return Some(
                self.provider
                    .resolve_placeholder(one, Some(two), placeholder),
            );
        }
        None
    }
}

impl TabExpansion {
    fn replace(
        &self,
        context: &PlaceholderContext<'_>,
        player: &PlayerSnapshot,
        inner: &str,
    ) -> String {
        let mut text = context.resolve_nested(inner);

        for _ in 0..crate::engine::DEFAULT_MAX_NESTING_DEPTH {
            let next = self.provider.resolve_placeholder(player, None, &text);
            if next == text {
                break;
            }
            text = next;
        }

        text
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::{PapiConfig, ServerSnapshot};

    struct Provider {
        calls: AtomicUsize,
    }

    impl TabProvider for Provider {
        fn expansion_value(&self, player: &PlayerSnapshot, key: &str) -> Option<String> {
            match key {
                "tabprefix" => Some(format!("[{}] %server_name%", player.name)),
                "scoreboard_visible" => Some("true".to_string()),
                _ => None,
            }
        }

        fn resolve_placeholder(
            &self,
            viewer: &PlayerSnapshot,
            target: Option<&PlayerSnapshot>,
            placeholder: &str,
        ) -> String {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if placeholder.starts_with('<') {
                return placeholder.to_string();
            }
            match target {
                Some(target) => format!("{}>{}:{placeholder}", viewer.name, target.name),
                None => format!("<{placeholder}>"),
            }
        }
    }

    fn player(name: &str) -> PlayerSnapshot {
        PlayerSnapshot {
            id: 1,
            name: name.to_string(),
            ..PlayerSnapshot::default()
        }
    }

    fn expansion() -> TabExpansion {
        TabExpansion::new(Arc::new(Provider {
            calls: AtomicUsize::new(0),
        }))
    }

    #[test]
    fn tab_prefixed_values() {
        let expansion = expansion();
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player("Alex");
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        assert_eq!(
            expansion.on_request(&context, "scoreboard_visible"),
            Some("true".to_string())
        );
        assert_eq!(expansion.on_request(&context, "missing"), None);
    }

    #[test]
    fn tab_raw_values() {
        let expansion = expansion();
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player("Alex");
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        assert_eq!(
            expansion.on_request(&context, "tabprefix_raw"),
            Some("[Alex] %server_name%".to_string())
        );
    }

    #[test]
    fn tab_replace_nested() {
        let expansion = expansion();
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player("Alex");
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        assert_eq!(
            expansion.on_request(&context, "replace_hello"),
            Some("<hello>".to_string())
        );
    }

    #[test]
    fn tab_replace_cycle_terminates() {
        let expansion = expansion();
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player("Alex");
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        let value = expansion
            .on_request(&context, "replace_again")
            .expect("handled");
        assert_eq!(value, "<again>");
    }

    #[test]
    fn tab_placeholder_bridge() {
        let expansion = expansion();
        let server = ServerSnapshot::default();
        let config = PapiConfig::default();
        let player = player("Alex");
        let context = PlaceholderContext::new(&server, &config).with_player(Some(&player));
        assert_eq!(
            expansion.on_request(&context, "placeholder_ping"),
            Some("<ping>".to_string())
        );
    }

    #[test]
    fn tab_relational() {
        let expansion = expansion();
        let one = player("Alex");
        let two = player("Bob");
        assert_eq!(
            expansion.on_relational(&one, &two, "replace_ping"),
            Some("Alex>Bob:ping".to_string())
        );
    }
}
