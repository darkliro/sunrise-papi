//! Resolution engine (upstream `PlaceholderAPI` static facade).
//!
//! The engine is a thin, lock-safe facade over [`crate::parser`] and [`crate::registry`]. It never
//! rescans its own output; nested resolution happens only through the injected
//! [`crate::NestedResolver`] and is bounded by [`DEFAULT_MAX_NESTING_DEPTH`].

use std::sync::Arc;

use crate::{
    Closure, NestedResolver, PapiConfig, PlaceholderContext, PlayerSnapshot, ServerSnapshot,
    parser, registry::PapiRegistry,
};

/// Default recursion budget, matching TAB's `DEFAULT_MAX_NESTING_DEPTH`.
pub const DEFAULT_MAX_NESTING_DEPTH: usize = 10;

pub struct PlaceholderEngine {
    registry: Arc<PapiRegistry>,
    config: Arc<PapiConfig>,
}

impl PlaceholderEngine {
    pub fn new(registry: Arc<PapiRegistry>, config: Arc<PapiConfig>) -> Self {
        Self { registry, config }
    }

    pub fn registry(&self) -> &Arc<PapiRegistry> {
        &self.registry
    }

    pub fn config(&self) -> &Arc<PapiConfig> {
        &self.config
    }

    /// Resolve `%identifier_params%` placeholders.
    pub fn set_placeholders(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
    ) -> String {
        self.render(Closure::Percent, server, player, text, 0)
    }

    /// Resolve `{identifier_params}` placeholders.
    pub fn set_bracket_placeholders(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
    ) -> String {
        self.render(Closure::Bracket, server, player, text, 0)
    }

    pub fn set_placeholders_list(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        lines: &[String],
    ) -> Vec<String> {
        lines
            .iter()
            .map(|line| self.set_placeholders(server, player, line))
            .collect()
    }

    pub fn set_bracket_placeholders_list(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        lines: &[String],
    ) -> Vec<String> {
        lines
            .iter()
            .map(|line| self.set_bracket_placeholders(server, player, line))
            .collect()
    }

    /// Resolve `%rel_<identifier>_<params>%` placeholders against two players.
    pub fn set_relational_placeholders(
        &self,
        one: &PlayerSnapshot,
        two: &PlayerSnapshot,
        text: &str,
    ) -> String {
        let matches = parser::scan_relational(text);
        if matches.is_empty() {
            return text.to_string();
        }

        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;

        for candidate in matches {
            let Some(expansion) = self.registry.get(&candidate.identifier) else {
                continue;
            };

            if let Some(value) = expansion.on_relational(one, two, &candidate.params) {
                out.push_str(&text[cursor..candidate.start]);
                out.push_str(&value);
                cursor = candidate.end;
            }
        }

        out.push_str(&text[cursor..]);
        out
    }

    pub fn set_relational_placeholders_list(
        &self,
        one: &PlayerSnapshot,
        two: &PlayerSnapshot,
        lines: &[String],
    ) -> Vec<String> {
        lines
            .iter()
            .map(|line| self.set_relational_placeholders(one, two, line))
            .collect()
    }

    /// Nesting entry point used by `%tab_replace_*%` / `%server_time_*%`.
    pub fn resolve_nested(
        &self,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
    ) -> String {
        self.render(Closure::Percent, server, player, text, 0)
    }

    fn render(
        &self,
        closure: Closure,
        server: &ServerSnapshot,
        player: Option<&PlayerSnapshot>,
        text: &str,
        depth: usize,
    ) -> String {
        let nested = EngineNested {
            engine: self,
            server,
            depth,
        };

        let context = PlaceholderContext::new(server, &self.config)
            .with_player(player)
            .with_nested(&nested);

        let registry = &self.registry;

        parser::resolve_with(text, closure, |identifier, params| {
            registry
                .get(identifier)
                .and_then(|expansion| expansion.on_request(&context, params))
        })
    }
}

struct EngineNested<'a> {
    engine: &'a PlaceholderEngine,
    server: &'a ServerSnapshot,
    depth: usize,
}

impl NestedResolver for EngineNested<'_> {
    fn resolve_text(&self, player: Option<&PlayerSnapshot>, text: &str) -> String {
        if self.depth >= DEFAULT_MAX_NESTING_DEPTH {
            return text.to_string();
        }

        self.engine
            .render(Closure::Percent, self.server, player, text, self.depth + 1)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::*;
    use crate::{Expansion, PlaceholderContext, RegistrationContext};

    struct MapExpansion(BTreeMap<String, Option<String>>);

    impl Expansion for MapExpansion {
        fn identifier(&self) -> &str {
            "map"
        }
        fn author(&self) -> &str {
            "tests"
        }
        fn version(&self) -> &str {
            "1"
        }
        fn on_request(&self, _context: &PlaceholderContext<'_>, params: &str) -> Option<String> {
            self.0.get(params).cloned().flatten()
        }
    }

    #[test]
    fn resolves_and_preserves_order() {
        let registry = Arc::new(PapiRegistry::new());
        let mut config = PapiConfig::default();
        registry
            .register(
                Arc::new(MapExpansion(BTreeMap::from([
                    ("name".to_string(), Some("Steve".to_string())),
                    ("empty".to_string(), Some(String::new())),
                ]))),
                crate::ExpansionType::Internal,
                &RegistrationContext {
                    enabled_plugins: &Default::default(),
                    server_version: "1.21",
                },
                &mut config,
            )
            .unwrap();

        let engine = PlaceholderEngine::new(Arc::clone(&registry), Arc::new(config));
        let server = ServerSnapshot::default();

        assert_eq!(
            engine.set_placeholders(&server, None, "Hi %map_name%!"),
            "Hi Steve!"
        );
        assert_eq!(engine.set_placeholders(&server, None, "%map_empty%"), "");
        assert_eq!(
            engine.set_placeholders(&server, None, "%map_none%"),
            "%map_none%"
        );
        assert_eq!(
            engine.set_placeholders_list(
                &server,
                None,
                &["%map_name%".to_string(), "%map_none%".to_string()]
            ),
            vec!["Steve".to_string(), "%map_none%".to_string()]
        );
    }
}
