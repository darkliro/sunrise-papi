//! Expansion registry (upstream `LocalExpansionManager`).
//!
//! All identifiers are ASCII-case-folded; entries are stored in a `BTreeMap` so snapshot reads are
//! already sorted. Lifecycle callbacks and registration hooks run without any registry lock held,
//! so an expansion may re-enter the registry from `start`/`stop`/`clear`/`cleanup`.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use crate::{Expansion, ExpansionType, PapiConfig, PapiError, PlayerRef, RegistrationContext};

/// Cancellable pre-registration guard.
pub type RegisterGuard = dyn Fn(&dyn Expansion) -> bool + Send + Sync;

/// Post-registration / post-unregistration observer.
pub type RegisterObserver = dyn Fn(&dyn Expansion) + Send + Sync;

/// Cancellable registration lifecycle callbacks.
#[derive(Default)]
pub struct RegistryHooks {
    /// Cancellable `ExpansionRegisterEvent` equivalent (return false = cancel).
    pub before_register: Option<Arc<RegisterGuard>>,
    pub after_register: Option<Arc<RegisterObserver>>,
    pub after_unregister: Option<Arc<RegisterObserver>>,
}

/// One registered expansion plus its provenance.
#[derive(Clone)]
pub struct Entry {
    pub expansion: Arc<dyn Expansion>,
    pub kind: ExpansionType,
}

/// Case-insensitive expansion registry.
#[derive(Default)]
pub struct PapiRegistry {
    entries: RwLock<BTreeMap<String, Entry>>,
    hooks: RegistryHooks,
}

impl PapiRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_hooks(hooks: RegistryHooks) -> Self {
        Self {
            entries: RwLock::new(BTreeMap::new()),
            hooks,
        }
    }

    /// Upstream `LocalExpansionManager#register`. Applies `can_register`, duplicate rules,
    /// configurable defaults, replacement, hooks, then invokes `Taskable::start`.
    /// Returns `Ok(false)` when a gate rejects the registration.
    pub fn register(
        &self,
        expansion: Arc<dyn Expansion>,
        kind: ExpansionType,
        ctx: &RegistrationContext<'_>,
        config: &mut PapiConfig,
    ) -> Result<bool, PapiError> {
        let identifier = normalize(expansion.identifier());
        if identifier.is_empty() {
            return Err(PapiError::InvalidIdentifier(
                expansion.identifier().to_string(),
            ));
        }

        if !expansion.can_register(ctx) {
            return Ok(false);
        }

        if kind == ExpansionType::External && self.is_registered(&identifier) {
            return Ok(false);
        }

        apply_defaults(config, &identifier, expansion.defaults());

        if let Some(previous) = self.take(&identifier) {
            self.finish_unregister(previous);
        }

        if let Some(hook) = &self.hooks.before_register
            && !hook(expansion.as_ref())
        {
            return Ok(false);
        }

        self.write()
            .insert(identifier.clone(), Entry { expansion, kind });

        let stored = self
            .get(&identifier)
            .expect("entry inserted immediately above");

        if let Some(hook) = &self.hooks.after_register {
            hook(stored.as_ref());
        }

        stored.start();
        Ok(true)
    }

    /// Remove an expansion by identifier. Fires the unregister hook, `stop` and `clear`.
    pub fn unregister(&self, identifier: &str) -> bool {
        match self.take(&normalize(identifier)) {
            Some(entry) => {
                self.finish_unregister(entry);
                true
            }
            None => false,
        }
    }

    pub fn get(&self, identifier: &str) -> Option<Arc<dyn Expansion>> {
        self.read()
            .get(&normalize(identifier))
            .map(|entry| Arc::clone(&entry.expansion))
    }

    pub fn is_registered(&self, identifier: &str) -> bool {
        self.read().contains_key(&normalize(identifier))
    }

    /// Linear case-insensitive scan over expansion names (upstream `findExpansionByName`).
    pub fn find_by_name(&self, name: &str) -> Option<Arc<dyn Expansion>> {
        self.read()
            .values()
            .find(|entry| entry.expansion.name().eq_ignore_ascii_case(name))
            .map(|entry| Arc::clone(&entry.expansion))
    }

    /// Sorted, deduplicated identifier snapshot.
    pub fn identifiers(&self) -> Vec<String> {
        self.read().keys().cloned().collect()
    }

    /// Sorted entry snapshot (identifier key order).
    pub fn entries(&self) -> Vec<Entry> {
        self.read().values().cloned().collect()
    }

    /// Reload path: tear down every expansion that does not ask to persist.
    pub fn unregister_all_non_persistent(&self) -> usize {
        let identifiers: Vec<String> = self
            .read()
            .iter()
            .filter(|(_, entry)| !entry.expansion.persist())
            .map(|(identifier, _)| identifier.clone())
            .collect();

        identifiers
            .into_iter()
            .filter(|identifier| self.unregister(identifier))
            .count()
    }

    /// `PlayerQuitEvent` fan-out (upstream `Cleanable#cleanup`).
    pub fn cleanup(&self, player: &PlayerRef) {
        let expansions: Vec<Arc<dyn Expansion>> = self
            .read()
            .values()
            .map(|entry| Arc::clone(&entry.expansion))
            .collect();

        for expansion in expansions {
            expansion.cleanup(player);
        }
    }

    fn take(&self, identifier: &str) -> Option<Entry> {
        self.write().remove(identifier)
    }

    fn finish_unregister(&self, entry: Entry) {
        if let Some(hook) = &self.hooks.after_unregister {
            hook(entry.expansion.as_ref());
        }

        entry.expansion.stop();
        entry.expansion.clear();
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<String, Entry>> {
        self.entries
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<String, Entry>> {
        self.entries
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

fn normalize(identifier: &str) -> String {
    identifier.to_ascii_lowercase()
}

fn apply_defaults(
    config: &mut PapiConfig,
    identifier: &str,
    defaults: BTreeMap<String, toml::Value>,
) {
    if defaults.is_empty() {
        return;
    }

    let section = config.expansions.entry(identifier.to_string()).or_default();

    for (key, value) in defaults {
        if key.is_empty() {
            continue;
        }

        if is_null_value(&value) {
            section.remove(&key);
        } else {
            section.entry(key).or_insert(value);
        }
    }
}

// TOML has no null, so `Configurable` deletion defaults use the literal string "null".
fn is_null_value(value: &toml::Value) -> bool {
    matches!(value, toml::Value::String(text) if text.eq_ignore_ascii_case("null"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct TestExpansion {
        id: String,
        persist: bool,
        can_register: bool,
        starts: Arc<AtomicUsize>,
    }

    impl Expansion for TestExpansion {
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
            self.can_register
        }

        fn start(&self) {
            self.starts.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn expansion(id: &str) -> Arc<dyn Expansion> {
        Arc::new(TestExpansion {
            id: id.to_string(),
            persist: false,
            can_register: true,
            starts: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn registration() -> RegistrationContext<'static> {
        static EMPTY: std::sync::LazyLock<std::collections::BTreeSet<String>> =
            std::sync::LazyLock::new(std::collections::BTreeSet::new);
        RegistrationContext {
            enabled_plugins: &EMPTY,
            server_version: "1.21",
        }
    }

    #[test]
    fn registration_and_lookup_are_case_insensitive() {
        let registry = PapiRegistry::new();
        let mut config = PapiConfig::default();
        assert!(
            registry
                .register(
                    expansion("Player"),
                    ExpansionType::Internal,
                    &registration(),
                    &mut config
                )
                .unwrap()
        );
        assert!(registry.is_registered("player"));
        assert!(registry.is_registered("PLAYER"));
        assert!(registry.get("pLaYeR").is_some());
        assert_eq!(registry.identifiers(), vec!["player".to_string()]);
    }

    #[test]
    fn external_duplicates_rejected_internal_replaces() {
        let registry = PapiRegistry::new();
        let mut config = PapiConfig::default();

        assert!(
            registry
                .register(
                    expansion("dup"),
                    ExpansionType::External,
                    &registration(),
                    &mut config
                )
                .unwrap()
        );
        assert!(
            !registry
                .register(
                    expansion("dup"),
                    ExpansionType::External,
                    &registration(),
                    &mut config
                )
                .unwrap()
        );
        assert!(
            registry
                .register(
                    expansion("dup"),
                    ExpansionType::Internal,
                    &registration(),
                    &mut config
                )
                .unwrap()
        );
    }

    #[test]
    fn persist_survives_reload() {
        let registry = PapiRegistry::new();
        let mut config = PapiConfig::default();

        let persistent = Arc::new(TestExpansion {
            id: "tab".to_string(),
            persist: true,
            can_register: true,
            starts: Arc::new(AtomicUsize::new(0)),
        });

        registry
            .register(
                persistent,
                ExpansionType::Internal,
                &registration(),
                &mut config,
            )
            .unwrap();
        registry
            .register(
                expansion("other"),
                ExpansionType::Internal,
                &registration(),
                &mut config,
            )
            .unwrap();

        assert_eq!(registry.unregister_all_non_persistent(), 1);
        assert!(registry.is_registered("tab"));
        assert!(!registry.is_registered("other"));
    }

    #[test]
    fn defaults_fill_missing_only() {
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

        registry
            .register(
                Arc::new(Defaults),
                ExpansionType::Internal,
                &registration(),
                &mut config,
            )
            .unwrap();

        assert_eq!(
            config.expansion_value("conf", "keep"),
            Some(&toml::Value::String("old".into()))
        );
        assert_eq!(
            config.expansion_value("conf", "add"),
            Some(&toml::Value::Integer(3))
        );
        assert_eq!(config.expansion_value("conf", "gone"), None);
    }
}
