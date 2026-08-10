use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Descriptor {
    pub name: String,
    pub plugin_id: String,
    pub version: String,
    pub author: String,
    pub description: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub exports: Vec<ExportSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigSpec>,
    #[serde(default)]
    pub commands: Vec<CommandListener>,
    #[serde(default)]
    pub events: Vec<EventListener>,
    #[serde(default)]
    pub crons: Vec<CronListener>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ConfigSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ExportSpec {
    pub name: String,
    pub description: String,
    #[serde(default = "empty_object")]
    pub params_schema: Value,
    #[serde(default = "empty_object")]
    pub result_schema: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CommandListener {
    pub name: String,
    pub id: String,
    pub description: String,
    pub pattern: String,
    #[serde(default)]
    pub match_raw: bool,
    pub handler: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EventListener {
    pub name: String,
    pub id: String,
    pub description: String,
    pub event: String,
    pub handler: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CronListener {
    pub name: String,
    pub id: String,
    pub description: String,
    pub schedule: String,
    pub handler: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandMatch {
    pub full: String,
    #[serde(default)]
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HandleResult {
    /// Whether this handle invocation actually processed the command.
    /// Soft-filter / no-op paths should leave this false (default).
    #[serde(default)]
    pub handled: bool,
}

impl HandleResult {
    pub fn handled() -> Self {
        Self { handled: true }
    }

    pub fn ignored() -> Self {
        Self { handled: false }
    }
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

/// Ensure array fields are non-nil style (empty vec) and schemas are valid objects.
pub fn ensure_descriptor_arrays(d: &mut Descriptor) {
    for export in &mut d.exports {
        if !export.params_schema.is_object() {
            export.params_schema = empty_object();
        }
        if !export.result_schema.is_object() {
            export.result_schema = empty_object();
        }
    }
    if let Some(cfg) = d.config.as_mut() {
        if let Some(schema) = cfg.schema.as_mut() {
            if !schema.is_object() {
                *schema = empty_object();
            }
        } else {
            cfg.schema = Some(empty_object());
        }
        if let Some(default) = cfg.default.as_mut() {
            if !default.is_object() {
                *default = empty_object();
            }
        } else {
            cfg.default = Some(empty_object());
        }
    }
}

impl Descriptor {
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut d = self.clone();
        ensure_descriptor_arrays(&mut d);
        serde_json::to_vec(&d)
    }

    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let mut d: Self = serde_json::from_slice(bytes)?;
        ensure_descriptor_arrays(&mut d);
        Ok(d)
    }
}
