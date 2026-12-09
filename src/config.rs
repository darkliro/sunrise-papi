//! Configuration loading, validation and serialization.
//!
//! The shipped upstream YAML schema maps 1:1 onto TOML:
//!
//! ```toml
//! [boolean]
//! 'true' = "yes"
//! 'false' = "no"
//! ```
//!
//! Unknown top-level keys are ignored. `[expansions.<identifier>]` sections are flattened to
//! literal dotted keys so `PapiConfig::expansion_value(id, "ping_color.high")` works for both
//! registry defaults and file-provided nested tables.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{PapiConfig, PapiError, timefmt::JavaDateFormat};

/// eCloud catalogue sort order (upstream `ExpansionSort`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudSort {
    Name,
    Author,
    Latest,
}

impl CloudSort {
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("name") {
            Some(Self::Name)
        } else if raw.eq_ignore_ascii_case("author") {
            Some(Self::Author)
        } else if raw.eq_ignore_ascii_case("latest") {
            Some(Self::Latest)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigWarning(pub String);

impl PapiConfig {
    pub fn from_toml_str(text: &str) -> Result<Self, PapiError> {
        let table: toml::Table = toml::from_str(text)
            .map_err(|error| PapiError::Config(format!("invalid TOML: {error}")))?;

        let mut config = PapiConfig::default();

        if let Some(value) = table.get("check_updates") {
            config.check_updates = scalar_bool(value, "check_updates")?;
        }
        if let Some(value) = table.get("cloud_enabled") {
            config.cloud_enabled = scalar_bool(value, "cloud_enabled")?;
        }
        if let Some(value) = table.get("cloud_sorting") {
            config.cloud_sorting = scalar_string(value, "cloud_sorting")?.to_string();
        }
        if let Some(value) = table.get("date_format") {
            config.date_format = scalar_string(value, "date_format")?.to_string();
        }
        if let Some(value) = table.get("detect_malicious_expansions") {
            config.detect_malicious_expansions = scalar_bool(value, "detect_malicious_expansions")?;
        }
        if let Some(value) = table.get("use_adventure_provided_replacer") {
            config.use_adventure_provided_replacer =
                scalar_bool(value, "use_adventure_provided_replacer")?;
        }
        if let Some(value) = table.get("debug") {
            config.debug = scalar_bool(value, "debug")?;
        }

        if let Some(value) = table.get("boolean") {
            let booleans = value
                .as_table()
                .ok_or_else(|| PapiError::Config("`boolean` must be a table".to_string()))?;

            if let Some(value) = booleans.get("true") {
                config.boolean_true = scalar_string(value, "boolean.true")?.to_string();
            }
            if let Some(value) = booleans.get("false") {
                config.boolean_false = scalar_string(value, "boolean.false")?.to_string();
            }
        }

        if let Some(value) = table.get("expansions") {
            let expansions = value
                .as_table()
                .ok_or_else(|| PapiError::Config("`expansions` must be a table".to_string()))?;

            for (identifier, section) in expansions {
                let flattened = config
                    .expansions
                    .entry(identifier.to_ascii_lowercase())
                    .or_default();

                if let Some(section) = section.as_table() {
                    flatten_table(section, "", flattened);
                }
            }
        }

        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, PapiError> {
        let text = std::fs::read_to_string(path).map_err(|error| {
            PapiError::Config(format!("failed to read {}: {error}", path.display()))
        })?;
        Self::from_toml_str(&text)
    }

    pub fn to_toml_string(&self) -> Result<String, PapiError> {
        let mut root = toml::Table::new();

        root.insert("check_updates".into(), self.check_updates.into());
        root.insert("cloud_enabled".into(), self.cloud_enabled.into());
        root.insert("cloud_sorting".into(), self.cloud_sorting.clone().into());
        root.insert("date_format".into(), self.date_format.clone().into());
        root.insert(
            "detect_malicious_expansions".into(),
            self.detect_malicious_expansions.into(),
        );
        root.insert(
            "use_adventure_provided_replacer".into(),
            self.use_adventure_provided_replacer.into(),
        );
        root.insert("debug".into(), self.debug.into());

        let mut booleans = toml::Table::new();
        booleans.insert("true".into(), self.boolean_true.clone().into());
        booleans.insert("false".into(), self.boolean_false.clone().into());
        root.insert("boolean".into(), toml::Value::Table(booleans));

        if !self.expansions.is_empty() {
            let mut expansions = toml::Table::new();
            for (identifier, section) in &self.expansions {
                let mut table = toml::Table::new();
                for (key, value) in section {
                    table.insert(key.clone(), value.clone());
                }
                expansions.insert(identifier.clone(), toml::Value::Table(table));
            }
            root.insert("expansions".into(), toml::Value::Table(expansions));
        }

        toml::to_string(&root).map_err(|error| PapiError::Config(format!("TOML encode: {error}")))
    }

    /// Non-fatal configuration problems, matching upstream's lazy validation.
    pub fn validate(&self) -> Vec<ConfigWarning> {
        let mut warnings = Vec::new();

        if JavaDateFormat::new(&self.date_format).is_err() {
            warnings.push(ConfigWarning(format!(
                "invalid date_format `{}`; the default will be used",
                self.date_format
            )));
        }

        if self.cloud_sort().is_none() {
            warnings.push(ConfigWarning(format!(
                "invalid cloud_sorting `{}`; catalogue sorting is disabled",
                self.cloud_sorting
            )));
        }

        warnings
    }

    pub fn cloud_sort(&self) -> Option<CloudSort> {
        CloudSort::parse(&self.cloud_sorting)
    }
}

fn flatten_table(table: &toml::Table, prefix: &str, out: &mut BTreeMap<String, toml::Value>) {
    for (key, value) in table {
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };

        match value {
            toml::Value::Table(nested) => flatten_table(nested, &full, out),
            other => {
                out.insert(full, other.clone());
            }
        }
    }
}

fn scalar_bool(value: &toml::Value, key: &str) -> Result<bool, PapiError> {
    value
        .as_bool()
        .ok_or_else(|| PapiError::Config(format!("`{key}` must be a boolean")))
}

fn scalar_string<'a>(value: &'a toml::Value, key: &str) -> Result<&'a str, PapiError> {
    value
        .as_str()
        .ok_or_else(|| PapiError::Config(format!("`{key}` must be a string")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shipped_schema() {
        let config = PapiConfig::from_toml_str(
            r#"
            check_updates = false
            cloud_enabled = false
            cloud_sorting = "author"
            date_format = "yyyy-MM-dd"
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
        assert_eq!(config.cloud_sort(), Some(CloudSort::Author));
        assert_eq!(config.boolean(true), "yes");
        assert_eq!(config.boolean(false), "no");
        assert!(config.debug);
    }

    #[test]
    fn partial_config_uses_defaults_and_flattens_expansions() {
        let config = PapiConfig::from_toml_str(
            r#"
            [expansions.Player]
            ping_color.high = "red"
            "#,
        )
        .unwrap();

        assert!(config.check_updates);
        assert_eq!(
            config.expansion_value("player", "ping_color.high"),
            Some(&toml::Value::String("red".to_string()))
        );
    }

    #[test]
    fn roundtrips() {
        let source = r#"
        cloud_sorting = "latest"

        [boolean]
        'true' = "on"
        'false' = "off"

        [expansions.vault]
        formatting.k = "K"
        "#;

        let config = PapiConfig::from_toml_str(source).unwrap();
        let encoded = config.to_toml_string().unwrap();
        let decoded = PapiConfig::from_toml_str(&encoded).unwrap();
        assert_eq!(config, decoded);
    }

    #[test]
    fn validate_reports_bad_values() {
        let config = PapiConfig {
            date_format: "not-a-pattern z".to_string(),
            cloud_sorting: "bogus".to_string(),
            ..PapiConfig::default()
        };

        let warnings = config.validate();
        assert_eq!(warnings.len(), 2);
    }
}
