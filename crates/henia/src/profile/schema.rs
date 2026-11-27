//! JSON schemas config files validate against: the pinned ones henia
//! embeds and the ones the host fetched.

use std::collections::BTreeMap;

use serde_json::Value;

use super::ProfileError;

/// The schemas henia embeds, by URL.
const PINNED: [(&str, &str); 4] = [
    (
        "https://www.schemastore.org/claude-code-settings.json",
        include_str!("../../schemas/www.schemastore.org_claude-code-settings-a93b7523.json"),
    ),
    (
        "https://developers.openai.com/codex/config-schema.json",
        include_str!("../../schemas/developers.openai.com_codex_config-schema-07e8ea6a.json"),
    ),
    (
        "https://pi.dev/schemas/settings.schema.json",
        include_str!("../../schemas/pi.dev_schemas_settings.schema-60fa2904.json"),
    ),
    (
        "https://raw.githubusercontent.com/can1357/oh-my-pi/main/packages/coding-agent/src/config/mcp-schema.json",
        include_str!(
            "../../schemas/raw.githubusercontent.com_can1357_oh-my-pi_main_packages_coding-agent_src_config_mcp-schema-1634321f.json"
        ),
    ),
];

/// JSON schema texts by URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schemas(BTreeMap<String, String>);

impl Schemas {
    /// The schemas henia embeds.
    #[must_use]
    pub fn pinned() -> Self {
        Self(
            PINNED
                .iter()
                .map(|(url, text)| ((*url).to_owned(), (*text).to_owned()))
                .collect(),
        )
    }

    /// These schemas with `text`, as `host::System::schema` fetched it, for
    /// `url`.
    #[must_use]
    pub fn with(mut self, url: String, text: String) -> Self {
        self.0.insert(url, text);
        self
    }

    /// Validates `value` against the schema of `url`.
    ///
    /// # Errors
    ///
    /// When the schema is unknown or does not compile, or `value` breaks it.
    pub fn validate(&self, url: &str, value: &Value) -> Result<(), ProfileError> {
        let unavailable = |reason: String| ProfileError::SchemaUnavailable {
            url: url.to_owned(),
            reason,
        };
        let text = self
            .0
            .get(url)
            .ok_or_else(|| unavailable("not pinned and not fetched".to_owned()))?;
        let schema: Value =
            serde_json::from_str(text).map_err(|error| unavailable(error.to_string()))?;
        let validator =
            jsonschema::validator_for(&schema).map_err(|error| unavailable(error.to_string()))?;
        let errors: Vec<String> = validator
            .iter_errors(value)
            .map(|error| format!("{}: {error}", error.instance_path()))
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ProfileError::SchemaViolation(errors.join("; ")))
        }
    }
}
