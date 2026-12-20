//! Installed extensions: the list, turning them on and off, the marketplace and updates.

use super::*;

pub(super) fn get_plugin_enabled(db: &DbState, id: &str, default_val: bool) -> bool {
    let Ok(conn) = db.0.lock() else {
        return default_val;
    };
    let key = format!("plugin.{id}.enabled");
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .map(|v| v == "1" || v == "true")
    .unwrap_or(default_val)
}

pub(super) fn get_cookies_browser(db: &DbState) -> String {
    let Ok(conn) = db.0.lock() else {
        return String::new();
    };
    conn.query_row(
        "SELECT value FROM settings WHERE key='plugin.cookies_browser'",
        [],
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_default()
}

pub(super) fn get_plugin_cookies_browser(db: &DbState, id: &str) -> String {
    if let Ok(conn) = db.0.lock() {
        let key = format!("plugin.{id}.cookies_browser");
        if let Ok(val) = conn.query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get::<_, String>(0),
        ) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && trimmed != "default" {
                return trimmed.to_string();
            }
        }
    }
    get_cookies_browser(db)
}

pub fn is_allowed_cookies_browser(browser: &str) -> bool {
    matches!(
        browser.trim().to_lowercase().as_str(),
        "chrome" | "edge" | "firefox" | "brave" | "opera" | "vivaldi" | "safari"
    )
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn list_plugins(app: AppHandle, db: State<'_, DbState>) -> Vec<PluginInfo> {
    all_adapters(&app)
        .into_iter()
        .map(|a| {
            let mut info = a.info();
            info.enabled = get_plugin_enabled(&db, &info.id, info.enabled);
            info
        })
        .collect()
}

pub(super) fn registry_url(db: &DbState) -> Result<String, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(conn
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![REGISTRY_URL_KEY],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| registry::DEFAULT_REGISTRY_URL.to_string()))
}

/// Settings key of the registry the extension list and installs come from.
pub const REGISTRY_URL_KEY: &str = "plugin.registry_url";

/// Points the extension list at another registry (an empty `url` goes back to
/// the default). A registry decides which scripts get installed, so a change
/// away from the default is shown to the user in a system dialog, which a
/// script in the page cannot answer. Returns whether the change was made.
#[tauri::command]
pub async fn set_registry_url(
    app: AppHandle,
    db: State<'_, DbState>,
    url: String,
) -> Result<bool, String> {
    let url = url.trim().to_string();
    if url == registry_url(&db)? {
        return Ok(true);
    }
    if !url.is_empty() && url != registry::DEFAULT_REGISTRY_URL {
        let vietnamese = current_locale().lang == "vi";
        let (title, body, ok, cancel) = if vietnamese {
            (
                "Đổi nguồn extension",
                format!(
                    "Extension sẽ được tải và cài từ:\n\n{url}\n\nChỉ đồng ý nếu chính bạn vừa nhập địa chỉ này và tin nguồn đó: extension từ đây được chạy trong app."
                ),
                "Dùng nguồn này",
                "Hủy",
            )
        } else {
            (
                "Change extension source",
                format!(
                    "Extensions will be downloaded and installed from:\n\n{url}\n\nOnly agree if you typed this address yourself and trust it: extensions from it run inside the app."
                ),
                "Use this source",
                "Cancel",
            )
        };
        let handle = app.clone();
        let agreed = tauri::async_runtime::spawn_blocking(move || {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
            let mut dialog = handle
                .dialog()
                .message(body)
                .title(title)
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom(
                    ok.into(),
                    cancel.into(),
                ));
            if let Some(window) = handle.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            dialog.blocking_show()
        })
        .await
        .map_err(|e| e.to_string())?;
        if !agreed {
            return Ok(false);
        }
    }
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    if url.is_empty() {
        conn.execute(
            "DELETE FROM settings WHERE key=?1",
            params![REGISTRY_URL_KEY],
        )
    } else {
        conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
            params![REGISTRY_URL_KEY, url],
        )
    }
    .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub async fn fetch_marketplace_extensions(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<registry::MarketplaceItem>, String> {
    let reg_url = registry_url(&db)?;
    let installed_map: std::collections::HashMap<String, registry::PluginManifest> =
        registry::load_installed_manifests_from(&registry::plugins_dir(&app))
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect();

    tauri::async_runtime::spawn_blocking(move || {
        let catalog = registry::fetch_remote_registry(&reg_url)?;
        Ok(catalog
            .into_iter()
            .map(|manifest| {
                let old = installed_map.get(&manifest.id);
                let has_update =
                    old.is_some_and(|o| is_newer_version(&o.version, &manifest.version));
                registry::MarketplaceItem {
                    compatible: manifest.supports_current_platform(),
                    update_needs_review: has_update
                        && old.is_some_and(|o| registry::widens_access(o, &manifest)),
                    installed: old.is_some(),
                    installed_version: old.map(|o| o.version.clone()),
                    has_update,
                    manifest,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Installs (or updates) the extension `id` as the configured registry lists
/// it and turns it on. Only the id comes from the page: the manifest, and so
/// the script's address and checksum, are read from the registry here, so a
/// page cannot have the app install a script of its choosing.
#[tauri::command]
pub async fn install_marketplace_extension(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
) -> Result<(), String> {
    let reg_url = registry_url(&db)?;
    let catalog =
        tauri::async_runtime::spawn_blocking(move || registry::fetch_remote_registry(&reg_url))
            .await
            .map_err(|e| e.to_string())??;
    let manifest = catalog
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| err!("ext.notInRegistry", id = id))?;
    let manifest = install_manifest(&app, manifest).await?;
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{}.enabled", manifest.id);
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,'1') ON CONFLICT(key) DO UPDATE SET value='1'",
        params![key],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Downloads (for JS plugins) and saves an extension, showing its progress in
/// the corner. Leaves whether it is turned on to the caller.
pub(super) async fn install_manifest(
    app: &AppHandle,
    manifest: registry::PluginManifest,
) -> Result<registry::PluginManifest, String> {
    registry::validate_manifest(&manifest).map_err(|e| err!("ext.invalid", detail = e))?;
    if !manifest.supports_current_platform() {
        return Err(err!("ext.platform"));
    }
    let app_version = app.package_info().version.to_string();
    if is_newer_version(&app_version, &manifest.min_app_version) {
        return Err(err!("ext.needsApp", version = manifest.min_app_version));
    }
    let dir = registry::plugins_dir(app);
    // An installed one is being updated: the corner says so, with the version.
    let updating = registry::load_installed_manifests_from(&dir)
        .iter()
        .any(|m| m.id == manifest.id);
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (event, label) = if updating {
            (
                "extension-update",
                format!("{} v{}", manifest.name, manifest.version),
            )
        } else {
            ("extension-download", manifest.name.clone())
        };
        let mut progress = crate::utils::ProgressEmitter::new(&handle, event).with_label(&label);
        let result = if manifest.is_js() {
            registry::fetch_plugin_script(&manifest, &mut |got, total| progress.update(got, total))
                .and_then(|source| registry::save_js_plugin_to(&dir, &manifest, &source))
        } else {
            registry::save_manifest_to(&dir, &manifest)
        };
        progress.finish(result.as_ref().err());
        result.map(|()| manifest)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings key that turns automatic updates off for one extension ("0");
/// they are on by default.
pub fn auto_update_key(id: &str) -> String {
    format!("plugin.{id}.auto_update")
}

/// Whether the registry's manifest of an extension has something the
/// installed one lacks at the same version: a field an older app did not know
/// and so left out when it saved it. Both are read by this app, so a field it
/// does not know itself is left out of both and never asks for an update.
fn lacks_fields(installed: &registry::PluginManifest, catalog: &registry::PluginManifest) -> bool {
    fn lacks(have: &serde_json::Value, want: &serde_json::Value) -> bool {
        match (have, want) {
            (serde_json::Value::Object(h), serde_json::Value::Object(w)) => {
                w.iter().any(|(k, v)| match h.get(k) {
                    None => !v.is_null(),
                    Some(hv) => lacks(hv, v),
                })
            }
            _ => false,
        }
    }
    match (
        serde_json::to_value(installed),
        serde_json::to_value(catalog),
    ) {
        (Ok(have), Ok(want)) => lacks(&have, &want),
        _ => false,
    }
}

/// Which installed extensions to update from the registry: newer (or the same
/// version with fields the installed one lacks, see `lacks_fields`), made for
/// this app version and device, not reaching further than the installed
/// version (`registry::widens_access`), and not opted out of automatic updates.
pub(super) fn pick_auto_updates(
    installed: &[registry::PluginManifest],
    catalog: Vec<registry::PluginManifest>,
    app_version: &str,
    auto_update_on: impl Fn(&str) -> bool,
) -> Vec<registry::PluginManifest> {
    catalog
        .into_iter()
        .filter(|m| {
            installed.iter().any(|i| {
                i.id == m.id
                    && (is_newer_version(&i.version, &m.version)
                        || (i.version == m.version && lacks_fields(i, m)))
                    && !registry::widens_access(i, m)
            }) && m.supports_current_platform()
                && !is_newer_version(app_version, &m.min_app_version)
                && auto_update_on(&m.id)
        })
        .collect()
}

/// Updates the installed extensions that have a newer version in the
/// registry, unless the user turned automatic updates off for them. Returns
/// the names of those updated. Whether each is turned on stays as it was.
#[tauri::command]
pub async fn auto_update_extensions(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let reg_url = registry_url(&db)?;
    let installed = registry::load_installed_manifests_from(&registry::plugins_dir(&app));
    if installed.is_empty() {
        return Ok(Vec::new());
    }
    let off: std::collections::HashSet<String> = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        installed
            .iter()
            .filter(|m| {
                conn.query_row(
                    "SELECT value FROM settings WHERE key=?1",
                    params![auto_update_key(&m.id)],
                    |r| r.get::<_, String>(0),
                )
                .is_ok_and(|v| v.trim() == "0")
            })
            .map(|m| m.id.clone())
            .collect()
    };
    let catalog =
        tauri::async_runtime::spawn_blocking(move || registry::fetch_remote_registry(&reg_url))
            .await
            .map_err(|e| e.to_string())??;
    let app_version = app.package_info().version.to_string();
    let mut updated = Vec::new();
    for m in pick_auto_updates(&installed, catalog, &app_version, |id| !off.contains(id)) {
        let name = m.name.clone();
        // One that fails is tried again at the next check.
        if install_manifest(&app, m).await.is_ok() {
            updated.push(name);
        }
    }
    Ok(updated)
}

// Off the UI thread: touches the disk or spawns a process.
#[tauri::command(async)]
pub fn uninstall_marketplace_extension(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
) -> Result<(), String> {
    let dir = registry::plugins_dir(&app);
    registry::remove_manifest_from(&dir, &id)?;
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{id}.enabled");
    let _ = conn.execute("DELETE FROM settings WHERE key=?1", params![key]);
    let _ = conn.execute(
        "DELETE FROM settings WHERE key=?1",
        params![auto_update_key(&id)],
    );
    Ok(())
}

#[tauri::command]
pub fn set_plugin_enabled(db: State<'_, DbState>, id: String, enabled: bool) -> Result<(), String> {
    if id.trim() == "local" && !enabled {
        return Err(err!("ext.cannotDisableLocal"));
    }
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let key = format!("plugin.{id}.enabled");
    let val = if enabled { "1" } else { "0" };
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, val],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cookies_browser_whitelist_blocks_invalid_inputs() {
        assert!(is_allowed_cookies_browser("chrome"));
        assert!(is_allowed_cookies_browser("Edge"));
        assert!(!is_allowed_cookies_browser("none"));
        assert!(!is_allowed_cookies_browser("chrome; rm -rf /"));
        assert!(!is_allowed_cookies_browser(""));
    }

    #[test]
    fn auto_update_picks_newer_allowed_extensions_only() {
        let m = |id: &str, version: &str, min_app: &str| -> registry::PluginManifest {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "version": version, "author": "me",
                "description": "x", "domains": ["example.com"], "min_app_version": min_app,
            }))
            .unwrap()
        };
        let installed = vec![
            m("aa", "1.0.0", "0.1.0"),
            m("bb", "1.0.0", "0.1.0"),
            m("cc", "1.0.0", "0.1.0"),
            m("dd", "2.0.0", "0.1.0"),
        ];
        let catalog = vec![
            m("aa", "1.1.0", "0.1.0"), // newer: updated
            m("bb", "1.1.0", "0.1.0"), // user turned it off
            m("cc", "1.1.0", "9.0.0"), // needs a newer app
            m("dd", "1.0.0", "0.1.0"), // older than installed
            m("ee", "1.0.0", "0.1.0"), // not installed
        ];
        let picked = pick_auto_updates(&installed, catalog, "0.1.0", |id| id != "bb");
        let ids: Vec<&str> = picked.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["aa"]);
    }

    #[test]
    fn a_manifest_an_older_app_saved_without_new_fields_is_installed_again() {
        let m = |extra: serde_json::Value| -> registry::PluginManifest {
            let mut v = serde_json::json!({
                "id": "src", "name": "src", "version": "1.0.0", "author": "me",
                "description": "x", "domains": ["example.com"], "kind": "source",
                "search_prefix": "ytsearch", "ytdlp": { "feed_needs_login": false },
            });
            if let (Some(o), serde_json::Value::Object(e)) = (v.as_object_mut(), extra) {
                o.extend(e);
            }
            serde_json::from_value(v).unwrap()
        };
        let full = m(serde_json::json!({
            "canonical_url_rules": [{ "pattern": "^https://ex\\.am/(\\w+)", "replace": "https://example.com/v/$1" }],
            "ytdlp": { "feed_url": ":ytrec", "feed_needs_login": true },
        }));
        let stripped = m(serde_json::json!({}));
        assert!(lacks_fields(&stripped, &full));
        assert!(!lacks_fields(&full, &full));
        assert!(
            !lacks_fields(&full, &stripped),
            "an older registry is no reason"
        );
        let picked = pick_auto_updates(
            std::slice::from_ref(&stripped),
            vec![full.clone()],
            "0.1.0",
            |_| true,
        );
        assert_eq!(picked.len(), 1);
        assert!(pick_auto_updates(
            std::slice::from_ref(&full),
            vec![full.clone()],
            "0.1.0",
            |_| true
        )
        .is_empty());
    }

    #[test]
    fn updates_asking_for_more_access_wait_for_the_user() {
        let js = |version: &str, perms: &[&str], hosts: &[&str]| -> registry::PluginManifest {
            serde_json::from_value(serde_json::json!({
                "id": "jj", "name": "jj", "version": version, "author": "me",
                "description": "x", "domains": ["example.com"],
                "main_url": "https://example.com/main.js", "main_sha256": "a".repeat(64),
                "permissions": perms, "hosts": hosts,
            }))
            .unwrap()
        };
        let old = js("1.0.0", &["network"], &["api.example.com"]);
        assert!(!registry::widens_access(
            &old,
            &js("1.1.0", &["network"], &["api.example.com"])
        ));
        assert!(!registry::widens_access(&old, &js("1.1.0", &[], &[])));
        assert!(registry::widens_access(
            &old,
            &js("1.1.0", &["network", "storage"], &["api.example.com"])
        ));
        assert!(registry::widens_access(
            &old,
            &js("1.1.0", &["network"], &["evil.com"])
        ));
        let mut plain = js("1.0.0", &[], &[]);
        plain.main_url = None;
        plain.main_sha256 = None;
        assert!(registry::widens_access(&plain, &js("1.1.0", &[], &[])));
        let picked = pick_auto_updates(
            std::slice::from_ref(&old),
            vec![js("1.1.0", &["network"], &["evil.com"])],
            "0.1.0",
            |_| true,
        );
        assert!(picked.is_empty());
    }
}
