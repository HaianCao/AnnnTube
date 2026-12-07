use super::{
    apply_cookies_arg, classify_media_kind, PluginCapabilities, PluginContext, PluginInfo,
    RemoteVideoItem, SourcePlugin,
};
use crate::utils::{run_output_with_timeout, silent_cmd};
use std::time::Duration;

#[allow(clippy::too_many_arguments)]
pub fn ytdlp_search(
    ctx: &PluginContext<'_>,
    plugin_id: &str,
    plugin_name: &str,
    primary_domain: &str,
    prefix: &str,
    query: &str,
    limit: u32,
    offset: u32,
    short_only: bool,
) -> Result<Vec<RemoteVideoItem>, String> {
    let start = offset.saturating_add(1);
    let end = offset.saturating_add(limit);
    let mut cmd = silent_cmd(&ctx.ytdlp_bin);
    cmd.args([
        "--dump-json",
        "--flat-playlist",
        "--no-warnings",
        "--ignore-errors",
        "--playlist-start",
        &start.to_string(),
        "--playlist-end",
        &end.to_string(),
        &format!("{prefix}{end}:{query}"),
    ]);
    apply_cookies_arg(&mut cmd, &ctx.cookies_browser);
    let out = run_output_with_timeout(cmd, Duration::from_secs(20))
        .map_err(|e| format!("Tìm kiếm {plugin_name} thất bại ({e})"))?;

    if !out.status.success() && out.stdout.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("Tìm kiếm {plugin_name} thất bại (hãy kiểm tra Engine yt-dlp trong Extensions)")
        } else {
            err.chars().take(240).collect()
        });
    }

    let mut results = Vec::new();
    for (idx, line) in String::from_utf8_lossy(&out.stdout).lines().enumerate() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let id = v["id"].as_str().unwrap_or_default().to_string();
        let title = v["title"].as_str().unwrap_or("Video").to_string();
        let Some(webpage_url) = v["url"]
            .as_str()
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(String::from)
            .or_else(|| {
                v["webpage_url"]
                    .as_str()
                    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                    .map(String::from)
            })
            .or_else(|| {
                if plugin_id == "youtube" && !id.is_empty() {
                    Some(format!("https://{primary_domain}/watch?v={id}"))
                } else {
                    None
                }
            })
        else {
            continue;
        };
        let ie_key = v["ie_key"].as_str().unwrap_or("");
        let lower_url = webpage_url.to_lowercase();
        if ie_key.eq_ignore_ascii_case("YoutubeTab")
            || lower_url.contains("/channel/")
            || lower_url.contains("/playlist?")
            || lower_url.contains("/@")
            || lower_url.contains("/user/")
        {
            continue;
        }
        let thumbnail = v["thumbnail"]
            .as_str()
            .map(String::from)
            .or_else(|| {
                v["thumbnails"]
                    .as_array()
                    .and_then(|arr| arr.last())
                    .and_then(|t| t["url"].as_str())
                    .map(String::from)
            })
            .or_else(|| {
                if plugin_id == "youtube" && !id.is_empty() {
                    Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
                } else {
                    None
                }
            });
        let duration = v["duration"].as_f64().unwrap_or(0.0);
        let uploader = v["uploader"]
            .as_str()
            .or_else(|| v["channel"].as_str())
            .map(String::from);

        let media_kind = classify_media_kind(&webpage_url, &title, duration, short_only);
        results.push(RemoteVideoItem {
            id,
            plugin_id: plugin_id.into(),
            plugin_name: plugin_name.into(),
            title,
            webpage_url,
            thumbnail,
            duration,
            uploader,
            media_kind,
            tags: vec![plugin_id.into()],
            score: 1.0 - (idx as f32 * 0.01),
        });
    }
    Ok(results)
}

pub struct LocalPlugin;

impl SourcePlugin for LocalPlugin {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            schema_version: 1,
            min_app_version: "0.1.0".into(),
            id: "local".into(),
            name: "Thư viện trong máy (Local)".into(),
            version: "1.0.0".into(),
            author: "AnnnTube".into(),
            license: "GPL-3.0".into(),
            homepage: None,
            kind: "source".into(),
            description:
                "Nguồn video gốc trên máy: quét thư mục, nhập kèm mô tả/tags, phụ đề rời và nén AV1"
                    .into(),
            tags: vec!["local".into(), "av1".into(), "subtitles".into()],
            media_types: vec!["video".into(), "short".into(), "audio".into()],
            color_scheme: None,
            domains: vec![],
            login_url: None,
            icon_svg: None,
            readme: None,
            changelog: None,
            theme_vars: None,
            locale_code: None,
            locale_name: None,
            locale_dict: None,
            enabled: true,
            capabilities: PluginCapabilities {
                search: true,
                recommend: true,
                resolve: true,
                download: false,
            },
        }
    }

    fn matches_url(&self, url: &str) -> bool {
        let lower = url.trim().to_lowercase();
        !(lower.starts_with("http://") || lower.starts_with("https://"))
    }
}

pub fn builtin_adapters() -> Vec<Box<dyn SourcePlugin>> {
    vec![Box::new(LocalPlugin)]
}
