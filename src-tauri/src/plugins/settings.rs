//! Settings an extension asks the user for: an API key, a server address, a
//! quality to prefer. The manifest declares the fields (`settings`), the app
//! draws the form, and the script reads the values with `annn.settings`.
//! Values live next to the script, in `<id>.settings.json`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_FIELDS: usize = 20;
const MAX_OPTIONS: usize = 50;
const MAX_TEXT: usize = 2000;
const MAX_FILE_BYTES: usize = 64 * 1024;

/// Text the user sees: one string, or one per language (`{"en": …, "vi": …}`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum Text {
    One(String),
    ByLang(HashMap<String, String>),
}

impl Text {
    fn is_blank(&self) -> bool {
        match self {
            Text::One(s) => s.trim().is_empty(),
            Text::ByLang(m) => m.values().all(|s| s.trim().is_empty()),
        }
    }

    fn longest(&self) -> usize {
        match self {
            Text::One(s) => s.chars().count(),
            Text::ByLang(m) => m.values().map(|s| s.chars().count()).max().unwrap_or(0),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SettingOption {
    pub value: String,
    pub label: Text,
}

/// One field of an extension's settings form.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SettingField {
    /// What the script asks for, `annn.settings.get(key)`.
    pub key: String,
    /// `text`, `secret` (a key or token, never shown again once saved),
    /// `number`, `toggle` or `select`.
    #[serde(rename = "type")]
    pub kind: String,
    pub label: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The choices of a `select`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SettingOption>,
    /// Bounds of a `number`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

const KINDS: &[&str] = &["text", "secret", "number", "toggle", "select"];

/// Whether `value` is something field `f` can hold.
fn fits(f: &SettingField, value: &Value) -> Result<(), String> {
    let bad = || format!("'{}' cannot be {value}", f.key);
    match f.kind.as_str() {
        "text" | "secret" => {
            let s = value.as_str().ok_or_else(bad)?;
            if s.chars().count() > MAX_TEXT {
                return Err(format!("'{}' is longer than {MAX_TEXT} characters", f.key));
            }
        }
        "toggle" => {
            value.as_bool().ok_or_else(bad)?;
        }
        "number" => {
            let n = value.as_f64().filter(|n| n.is_finite()).ok_or_else(bad)?;
            if f.min.is_some_and(|m| n < m as f64) || f.max.is_some_and(|m| n > m as f64) {
                return Err(bad());
            }
        }
        "select" => {
            let s = value.as_str().ok_or_else(bad)?;
            if !f.options.iter().any(|o| o.value == s) {
                return Err(bad());
            }
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// Checks the `settings` of a manifest.
pub fn validate_fields(fields: &[SettingField]) -> Result<(), String> {
    if fields.len() > MAX_FIELDS {
        return Err(format!("At most {MAX_FIELDS} settings"));
    }
    let mut seen = std::collections::HashSet::new();
    for f in fields {
        let key_ok = (1..=32).contains(&f.key.len())
            && f.key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !key_ok {
            return Err(format!(
                "Setting key '{}' must be 1–32 characters of a-z, 0-9 and _",
                f.key
            ));
        }
        if !seen.insert(f.key.as_str()) {
            return Err(format!("Setting '{}' is declared twice", f.key));
        }
        if !KINDS.contains(&f.kind.as_str()) {
            return Err(format!(
                "Setting '{}' has an unknown type '{}' ({})",
                f.key,
                f.kind,
                KINDS.join(", ")
            ));
        }
        if f.label.is_blank() || f.label.longest() > 60 {
            return Err(format!(
                "Setting '{}' needs a label of 1–60 characters",
                f.key
            ));
        }
        if f.description.as_ref().is_some_and(|d| d.longest() > 300)
            || f.placeholder
                .as_ref()
                .is_some_and(|p| p.chars().count() > 100)
        {
            return Err(format!("Setting '{}' has too long a description", f.key));
        }
        if f.kind == "select" {
            if f.options.is_empty() || f.options.len() > MAX_OPTIONS {
                return Err(format!("Setting '{}' needs 1–{MAX_OPTIONS} options", f.key));
            }
            if f.options.iter().any(|o| o.label.is_blank()) {
                return Err(format!("An option of setting '{}' has no label", f.key));
            }
        }
        if f.kind == "secret" && f.default.is_some() {
            return Err(format!("Secret setting '{}' cannot have a default", f.key));
        }
        if let Some(d) = &f.default {
            fits(f, d).map_err(|e| format!("Default of {e}"))?;
        }
    }
    Ok(())
}

pub fn settings_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.settings.json"))
}

fn saved(path: &Path) -> Map<String, Value> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What the script sees: each field's saved value when it still fits the
/// field, else its default, else nothing (`text` and `secret` give "",
/// `toggle` false).
pub fn effective(fields: &[SettingField], path: &Path) -> Map<String, Value> {
    let saved = saved(path);
    fields
        .iter()
        .filter_map(|f| {
            let value = saved
                .get(&f.key)
                .filter(|v| fits(f, v).is_ok())
                .or(f.default.as_ref())
                .cloned()
                .or_else(|| match f.kind.as_str() {
                    "text" | "secret" => Some(Value::String(String::new())),
                    "toggle" => Some(Value::Bool(false)),
                    _ => None,
                })?;
            Some((f.key.clone(), value))
        })
        .collect()
}

/// What the form shows: the values, with each saved secret left out and
/// named in `secrets_set` instead, so a key never goes back to the page.
#[derive(Serialize, Debug, PartialEq)]
pub struct FormValues {
    pub values: Map<String, Value>,
    pub secrets_set: Vec<String>,
}

pub fn form_values(fields: &[SettingField], path: &Path) -> FormValues {
    let mut values = effective(fields, path);
    let mut secrets_set = Vec::new();
    for f in fields.iter().filter(|f| f.kind == "secret") {
        if values
            .remove(&f.key)
            .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        {
            secrets_set.push(f.key.clone());
        }
    }
    FormValues {
        values,
        secrets_set,
    }
}

/// Saves the form. Keys the manifest does not declare are refused, a secret
/// sent as `null` keeps the saved one, and `null` elsewhere goes back to the
/// default.
pub fn save(
    fields: &[SettingField],
    path: &Path,
    incoming: Map<String, Value>,
) -> Result<(), String> {
    let mut out = saved(path);
    out.retain(|k, _| fields.iter().any(|f| &f.key == k));
    for (key, value) in incoming {
        let f = fields
            .iter()
            .find(|f| f.key == key)
            .ok_or_else(|| format!("The extension has no setting '{key}'"))?;
        if value.is_null() {
            if f.kind != "secret" {
                out.remove(&key);
            }
            continue;
        }
        fits(f, &value)?;
        // An emptied secret is forgotten.
        if f.kind == "secret" && value.as_str() == Some("") {
            out.remove(&key);
            continue;
        }
        out.insert(key, value);
    }
    let json = serde_json::to_vec_pretty(&out).map_err(|e| e.to_string())?;
    if json.len() > MAX_FILE_BYTES {
        return Err("The settings are too large".into());
    }
    crate::utils::write_atomic(path, &json).map_err(|e| format!("Could not save the settings: {e}"))
}

/// The saved values of the fields that are no secret, for a backup.
pub fn without_secrets(fields: &[SettingField], path: &Path) -> Map<String, Value> {
    let mut values = saved(path);
    values.retain(|k, v| {
        fields
            .iter()
            .any(|f| &f.key == k && f.kind != "secret" && fits(f, v).is_ok())
    });
    values
}

/// Puts values from a backup back, those the installed extension still has a
/// field for. Its secrets stay as they are.
pub fn put_back(dir: &Path, id: &str, mut values: Map<String, Value>) -> Result<(), String> {
    if values.is_empty() {
        return Ok(());
    }
    let fields = installed_fields(dir, id)?;
    values.retain(|k, v| {
        fields
            .iter()
            .any(|f| &f.key == k && f.kind != "secret" && fits(f, v).is_ok())
    });
    save(&fields, &settings_path(dir, id), values)
}

/// The secrets saved, for another computer of the user (see `pair`).
pub fn secrets(fields: &[SettingField], path: &Path) -> Map<String, Value> {
    let mut values = saved(path);
    values.retain(|k, _| fields.iter().any(|f| &f.key == k && f.kind == "secret"));
    values
}

/// Saves secrets from another computer where none is saved here.
pub fn fill_secrets(dir: &Path, id: &str, mut values: Map<String, Value>) -> Result<(), String> {
    if values.is_empty() {
        return Ok(());
    }
    let fields = installed_fields(dir, id)?;
    let path = settings_path(dir, id);
    let here = saved(&path);
    values.retain(|k, v| {
        !here.contains_key(k)
            && fields
                .iter()
                .any(|f| &f.key == k && f.kind == "secret" && fits(f, v).is_ok())
    });
    save(&fields, &path, values)
}

#[derive(Serialize)]
pub struct PluginSettings {
    pub fields: Vec<SettingField>,
    #[serde(flatten)]
    pub form: FormValues,
}

fn installed_fields(dir: &Path, id: &str) -> Result<Vec<SettingField>, String> {
    if !super::registry::is_valid_plugin_id(id) {
        return Err(err!("ext.badId"));
    }
    let raw =
        std::fs::read(dir.join(format!("{id}.json"))).map_err(|_| err!("ext.notInstalled"))?;
    let m: super::registry::PluginManifest =
        serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    Ok(m.settings)
}

#[tauri::command(async)]
pub fn plugin_settings(app: tauri::AppHandle, id: String) -> Result<PluginSettings, String> {
    let dir = super::registry::plugins_dir(&app);
    let fields = installed_fields(&dir, id.trim())?;
    let form = form_values(&fields, &settings_path(&dir, id.trim()));
    Ok(PluginSettings { fields, form })
}

#[tauri::command(async)]
pub fn set_plugin_settings(
    app: tauri::AppHandle,
    id: String,
    values: Map<String, Value>,
) -> Result<(), String> {
    let dir = super::registry::plugins_dir(&app);
    let fields = installed_fields(&dir, id.trim())?;
    save(&fields, &settings_path(&dir, id.trim()), values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields() -> Vec<SettingField> {
        serde_json::from_value(json!([
            { "key": "server", "type": "text", "label": { "en": "Server", "vi": "Máy chủ" }, "default": "https://a.example" },
            { "key": "token", "type": "secret", "label": "Token" },
            { "key": "limit", "type": "number", "label": "Limit", "min": 1, "max": 50, "default": 20 },
            { "key": "hd", "type": "toggle", "label": "HD" },
            { "key": "lang", "type": "select", "label": "Language",
              "options": [{ "value": "en", "label": "English" }, { "value": "vi", "label": "Tiếng Việt" }] }
        ]))
        .unwrap()
    }

    #[test]
    fn secrets_leave_only_on_purpose_and_never_replace_one() {
        let path = temp_file("secrets");
        let dir = path.parent().unwrap();
        std::fs::write(
            dir.join("demo.json"),
            json!({ "id": "demo", "name": "Demo", "version": "1.0.0", "author": "A", "description": "D", "icon": "", "domains": [], "settings": fields() })
                .to_string(),
        )
        .unwrap();
        let map = |v: Value| v.as_object().unwrap().clone();
        save(&fields(), &path, map(json!({ "limit": 5 }))).unwrap();
        let theirs = json!({ "token": "theirs", "limit": 9 });
        fill_secrets(dir, "demo", map(theirs.clone())).unwrap();
        assert_eq!(saved(&path), map(json!({ "limit": 5, "token": "theirs" })));
        fill_secrets(dir, "demo", map(json!({ "token": "another" }))).unwrap();
        assert_eq!(secrets(&fields(), &path), map(json!({ "token": "theirs" })));
        assert_eq!(
            without_secrets(&fields(), &path),
            map(json!({ "limit": 5 }))
        );
        put_back(dir, "demo", map(json!({ "token": "x", "limit": 7 }))).unwrap();
        assert_eq!(saved(&path), map(json!({ "limit": 7, "token": "theirs" })));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("annn_settings_{name}_{}", crate::utils::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("demo.settings.json")
    }

    #[test]
    fn manifests_declare_fields_the_app_can_draw() {
        assert!(validate_fields(&fields()).is_ok());
        let one = |v: Value| -> Result<(), String> {
            validate_fields(&serde_json::from_value::<Vec<SettingField>>(json!([v])).unwrap())
        };
        assert!(one(json!({ "key": "Bad Key", "type": "text", "label": "x" })).is_err());
        assert!(one(json!({ "key": "a", "type": "color", "label": "x" })).is_err());
        assert!(one(json!({ "key": "a", "type": "text", "label": "" })).is_err());
        assert!(one(json!({ "key": "a", "type": "select", "label": "x" })).is_err());
        assert!(
            one(json!({ "key": "a", "type": "secret", "label": "x", "default": "k" })).is_err()
        );
        assert!(
            one(json!({ "key": "a", "type": "number", "label": "x", "max": 5, "default": 9 }))
                .is_err()
        );
        let twice: Vec<SettingField> = serde_json::from_value(json!([
            { "key": "a", "type": "text", "label": "x" },
            { "key": "a", "type": "toggle", "label": "y" }
        ]))
        .unwrap();
        assert!(validate_fields(&twice).is_err());
    }

    #[test]
    fn values_are_saved_checked_and_secrets_stay_out_of_the_form() {
        let f = fields();
        let path = temp_file("save");
        assert_eq!(
            Value::Object(effective(&f, &path)),
            json!({ "server": "https://a.example", "token": "", "limit": 20, "hd": false })
        );
        let map = |v: Value| v.as_object().unwrap().clone();
        save(
            &f,
            &path,
            map(json!({ "token": "abc", "limit": 5, "lang": "vi" })),
        )
        .unwrap();
        assert!(save(&f, &path, map(json!({ "limit": 99 }))).is_err());
        assert!(save(&f, &path, map(json!({ "lang": "fr" }))).is_err());
        assert!(save(&f, &path, map(json!({ "other": 1 }))).is_err());
        let form = form_values(&f, &path);
        assert_eq!(form.secrets_set, vec!["token".to_string()]);
        assert!(!form.values.contains_key("token"));
        assert_eq!(form.values["limit"], 5);
        // null keeps a secret and resets anything else.
        save(&f, &path, map(json!({ "token": null, "limit": null }))).unwrap();
        let seen = effective(&f, &path);
        assert_eq!(seen["token"], "abc");
        assert_eq!(seen["limit"], 20);
        assert_eq!(seen["lang"], "vi");
        // An emptied secret is forgotten.
        save(&f, &path, map(json!({ "token": "" }))).unwrap();
        assert_eq!(effective(&f, &path)["token"], "");
        // A saved value that no longer fits the field gives way to the default.
        std::fs::write(&path, r#"{"limit":"many","hd":true}"#).unwrap();
        let seen = effective(&f, &path);
        assert_eq!(seen["limit"], 20);
        assert_eq!(seen["hd"], true);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
