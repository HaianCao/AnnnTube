//! Running yt-dlp for a source: its options, and resolving a stream with it.

use super::*;

/// Whether this yt-dlp build lists `option` in its `--help`. Older builds fail
/// on options they do not know, so newer ones are only passed when listed. The
/// help text is read once per binary.
pub(super) fn ytdlp_supports(ytdlp: &Path, option: &str) -> bool {
    // By program file and its modification time: an update brings new options.
    type Help = (PathBuf, Option<std::time::SystemTime>, String);
    static HELP: std::sync::Mutex<Option<Help>> = std::sync::Mutex::new(None);
    let Ok(mut cache) = HELP.lock() else {
        return false;
    };
    let modified = std::fs::metadata(ytdlp).and_then(|m| m.modified()).ok();
    if let Some((_, _, help)) = cache
        .as_ref()
        .filter(|(p, m, _)| p == ytdlp && *m == modified)
    {
        return help.contains(option);
    }
    let (mut cmd, _temp) = engine_cmd(ytdlp);
    let help = cmd
        .arg("--help")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let known = help.contains(option);
    // One that did not run now may the next time.
    if !help.is_empty() {
        *cache = Some((ytdlp.to_path_buf(), modified, help));
    }
    known
}

/// Adds the attempt's extra options (see `ResolvePolicy`), leaving out any
/// this yt-dlp does not know so an older engine still runs.
pub fn apply_extra_args(cmd: &mut std::process::Command, ctx: &PluginContext<'_>) {
    for arg in &ctx.extra_args {
        if ytdlp_supports(&ctx.ytdlp_bin, arg) {
            cmd.arg(arg);
        }
    }
    if let Some(referer) = &ctx.referer {
        cmd.args(["--referer", referer]);
    }
}

pub(super) fn extract_stream_urls(v: &serde_json::Value) -> Option<(String, Option<String>)> {
    if let Some(req) = v["requested_formats"].as_array() {
        let mut video_url: Option<String> = None;
        let mut audio_url: Option<String> = None;
        for fmt in req {
            let Some(u) = fmt["url"].as_str() else {
                continue;
            };
            let vcodec = fmt["vcodec"].as_str().unwrap_or("none");
            let acodec = fmt["acodec"].as_str().unwrap_or("none");
            if vcodec != "none" && video_url.is_none() {
                video_url = Some(u.to_string());
            } else if (acodec != "none" || vcodec == "none") && audio_url.is_none() {
                // An audio-only format may not name its codec (Dailymotion HLS).
                audio_url = Some(u.to_string());
            }
        }
        if let Some(vu) = video_url {
            return Some((vu, audio_url));
        }
        if let Some(au) = audio_url {
            return Some((au, None));
        }
    }
    v["url"].as_str().map(|u| (u.to_string(), None))
}

/// Plain files first: they seek best. Sites that only serve HLS (Twitch VODs,
/// Dailymotion, Vimeo) come next, H.264 preferred, and play through the proxy,
/// which rewrites their playlists. One HLS variant is picked and the player
/// cannot step down on a slow line, so separate video is kept under ~6 Mbps
/// when it can be. Audio-only last, for podcasts and music.
pub(super) const STREAM_FORMAT: &str = concat!(
    "bv*[height<=1080][ext=mp4][protocol!*=m3u8]+ba[ext=m4a][protocol!*=m3u8]",
    "/bv*[height<=1080][protocol!*=m3u8]+ba[protocol!*=m3u8]",
    "/b[ext=mp4][protocol!*=m3u8]/b[protocol!*=m3u8]",
    "/b[height<=1080][vcodec!=?none]",
    "/bv*[height<=1080][vcodec^=avc1][tbr<=?6000]+ba",
    "/bv*[height<=1080][vcodec^=avc1]+ba/bv*[height<=1080]+ba",
    "/ba[ext=m4a][protocol!*=m3u8]/ba[protocol!*=m3u8]/b",
);

/// yt-dlp flags DRM it knows about; HLS playlists can still carry FairPlay or
/// Widevine keys it misses (Vimeo's player links), which no player here can
/// open, so the chosen playlist is read once to check.
pub(super) fn is_drm_protected(
    v: &serde_json::Value,
    stream_url: &str,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> bool {
    let flagged = |f: &serde_json::Value| f["has_drm"].as_bool() == Some(true);
    if flagged(v)
        || v["requested_formats"]
            .as_array()
            .is_some_and(|a| a.iter().any(flagged))
    {
        return true;
    }
    let hls = |f: &serde_json::Value| f["protocol"].as_str().is_some_and(|p| p.contains("m3u8"));
    let path = stream_url.split(['?', '#']).next().unwrap_or(stream_url);
    let is_hls = path.to_ascii_lowercase().ends_with(".m3u8")
        || hls(v)
        || v["requested_formats"]
            .as_array()
            .is_some_and(|a| a.iter().any(hls));
    if !is_hls {
        return false;
    }
    let mut req = crate::utils::http_client()
        .get(stream_url)
        .timeout(Duration::from_secs(8));
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    if let Some(ua) = user_agent {
        req = req.header("User-Agent", ua);
    }
    let Ok(resp) = req.send() else {
        return false;
    };
    let mut body = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::Read::take(resp, 1 << 20), &mut body);
    playlist_has_drm(&body)
}

pub(super) fn playlist_has_drm(body: &str) -> bool {
    body.lines().any(|l| {
        let l = l.trim();
        (l.starts_with("#EXT-X-KEY") || l.starts_with("#EXT-X-SESSION-KEY"))
            && (l.contains("skd://")
                || l.contains("com.apple.streamingkeydelivery")
                || l.contains("urn:uuid:")
                || l.contains("com.widevine")
                || l.contains("com.microsoft.playready"))
    })
}

/// `format` replaces `STREAM_FORMAT` when a source's manifest sets `ytdlp.format`.
pub fn default_ytdlp_resolve(
    ctx: &PluginContext<'_>,
    plugin_id: &str,
    url: &str,
    format: Option<&str>,
) -> Result<RemoteStreamInfo, String> {
    let run = || {
        let (mut cmd, _temp) = engine_cmd(&ctx.ytdlp_bin);
        cmd.args([
            "-f",
            format.unwrap_or(STREAM_FORMAT),
            "--no-playlist",
            "--no-warnings",
            "--dump-single-json",
        ]);
        let _cookies = ctx.cookies.apply(ctx.app, &mut cmd);
        apply_extra_args(&mut cmd, ctx);
        // Last, after "--": a link can never be read as an option.
        cmd.args(["--", url]);
        run_output_with_timeout(cmd, Duration::from_secs(25))
            .map_err(|e| err!("stream.failed", e = e))
    };
    let mut out = run()?;
    if !out.status.success()
        && ctx
            .cookies
            .failed_to_read(&String::from_utf8_lossy(&out.stderr))
    {
        // A public video plays without them.
        logs::error(
            plugin_id,
            "the browser's cookies cannot be read; going on without them",
        );
        out = run()?;
    }

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let lower = err.to_lowercase();
        if lower.contains("no video formats found")
            || lower.contains("there is no video")
            || lower.contains("slideshow")
        {
            return Err(err!("stream.imagesOnly"));
        }
        return Err(if err.is_empty() {
            err!("stream.none")
        } else {
            err.chars().take(240).collect()
        });
    }

    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| err!("stream.badMetadata", e = e))?;
    let (stream_url, audio_url) =
        extract_stream_urls(&v).ok_or_else(|| err!("stream.noDirectUrl"))?;
    let thumbnail = v["thumbnail"].as_str().map(String::from);
    let duration = v["duration"].as_f64().unwrap_or(0.0);
    let uploader = v["uploader"]
        .as_str()
        .or_else(|| v["channel"].as_str())
        .map(String::from);
    let title = details::clean_title(v["title"].as_str().unwrap_or(""), uploader.as_deref());
    let tags = v["tags"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .take(12)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let webpage_url = v["webpage_url"].as_str().unwrap_or(url).to_string();
    let subtitles = extract_subtitles(&v);
    let (referer, user_agent) = extract_http_headers(&v);
    let stream_headers = extract_stream_headers(&v);
    if is_drm_protected(&v, &stream_url, referer.as_deref(), user_agent.as_deref()) {
        return Err(err!("stream.drm"));
    }

    Ok(RemoteStreamInfo {
        plugin_id: plugin_id.to_string(),
        media_kind: String::new(),
        title,
        stream_url,
        audio_url,
        referer,
        user_agent,
        subtitles,
        webpage_url,
        thumbnail,
        duration,
        uploader,
        tags,
        details: details::from_ytdlp(&v, details::DESCRIPTION_CHARS),
        stream_headers,
        stream_session: None,
    })
}

/// Hands `info.stream_headers` to the proxy as a session. Credentials may go
/// to `own_hosts` (the extension's domains and hosts) and the stream's hosts.
pub fn attach_stream_session(info: &mut RemoteStreamInfo, own_hosts: &[String]) {
    let mut hosts = own_hosts.to_vec();
    hosts.extend(
        [Some(&info.stream_url), info.audio_url.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|u| headers::host_of(u)),
    );
    info.stream_session =
        crate::server::register_stream_session(std::mem::take(&mut info.stream_headers), hosts);
}

/// Headers yt-dlp says a stream needs beyond Referer and User-Agent: `Origin`
/// and credentials, cookies among them. yt-dlp's browser-like `Accept…` defaults are left out.
pub(super) fn extract_stream_headers(v: &serde_json::Value) -> Vec<(String, String)> {
    let mut maps: Vec<&serde_json::Map<String, serde_json::Value>> = v["requested_formats"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f["http_headers"].as_object())
                .collect()
        })
        .unwrap_or_default();
    if let Some(m) = v["http_headers"].as_object() {
        maps.push(m);
    }
    let cookie = extract_stream_cookies(v).map(|c| ("Cookie".to_string(), c));
    let named = maps.into_iter().flat_map(|m| {
        m.iter().filter_map(|(k, val)| {
            let wanted = k.eq_ignore_ascii_case("origin")
                || headers::kind(k) == Some(headers::Kind::Credential);
            match (wanted, val.as_str()) {
                (true, Some(x)) => Some((k.clone(), x.to_string())),
                _ => None,
            }
        })
    });
    headers::clean(cookie.into_iter().chain(named))
}

/// The cookies a stream's host asks for, as a `Cookie` header. yt-dlp gives
/// each format those its link needs, attributes included:
/// `a=1; Domain=.site.example; Path=/; b=2; Domain=…`.
fn extract_stream_cookies(v: &serde_json::Value) -> Option<String> {
    const ATTRIBUTES: [&str; 9] = [
        "domain", "path", "expires", "max-age", "secure", "httponly", "samesite", "version",
        "comment",
    ];
    let given = v["requested_formats"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(std::iter::once(v))
        .find_map(|f| f["cookies"].as_str().filter(|c| !c.trim().is_empty()))?;
    let pairs: Vec<String> = given
        .split(';')
        .map(str::trim)
        .filter_map(|part| part.split_once('='))
        .filter(|(name, _)| {
            !name.is_empty() && !ATTRIBUTES.iter().any(|a| name.eq_ignore_ascii_case(a))
        })
        .map(|(name, value)| format!("{name}={}", unquote_cookie(value)))
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

/// The value the site set. yt-dlp quotes one with special characters the way
/// Python does: `"a\054b"` for `a,b`, and `\"` for a quote.
fn unquote_cookie(value: &str) -> String {
    let Some(mut rest) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
        return value.to_string();
    };
    let mut out = String::new();
    while let Some((plain, escaped)) = rest.split_once('\\') {
        out.push_str(plain);
        let octal = escaped
            .get(..3)
            .and_then(|code| u8::from_str_radix(code, 8).ok());
        rest = match octal {
            Some(code) => {
                out.push(char::from(code));
                &escaped[3..]
            }
            None => {
                let mut chars = escaped.chars();
                out.extend(chars.next());
                chars.as_str()
            }
        };
    }
    out + rest
}

pub(super) fn extract_http_headers(v: &serde_json::Value) -> (Option<String>, Option<String>) {
    let hdrs = v["requested_formats"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|f| f["http_headers"].as_object())
        .or_else(|| v["http_headers"].as_object());
    let Some(map) = hdrs else {
        return (None, None);
    };
    let referer = map
        .get("Referer")
        .or_else(|| map.get("referer"))
        .and_then(|x| x.as_str())
        .map(String::from);
    let ua = map
        .get("User-Agent")
        .or_else(|| map.get("user-agent"))
        .and_then(|x| x.as_str())
        .map(String::from);
    (referer, ua)
}

pub(super) fn extract_subtitles(v: &serde_json::Value) -> Vec<RemoteSubtitle> {
    let mut out = Vec::new();
    // Languages found: the site's own subtitles come before automatic ones.
    let mut seen = std::collections::HashSet::new();
    let preferred = ["vi", "en", "ja", "zh-Hans", "zh-Hant", "ko"];

    for field in ["subtitles", "automatic_captions"] {
        let Some(obj) = v[field].as_object() else {
            continue;
        };
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort_by_key(|k| {
            preferred
                .iter()
                .position(|p| *p == k.as_str())
                .unwrap_or(99)
        });
        for lang in keys {
            if seen.contains(lang) {
                continue;
            }
            if let Some(arr) = obj[lang].as_array() {
                if let Some(vtt) = arr.iter().find(|item| item["ext"].as_str() == Some("vtt")) {
                    if let Some(url) = vtt["url"].as_str() {
                        seen.insert(lang.clone());
                        let name = vtt["name"].as_str().unwrap_or(lang.as_str());
                        let suffix = if field == "automatic_captions" {
                            " (Auto)"
                        } else {
                            ""
                        };
                        out.push(RemoteSubtitle {
                            lang: lang.clone(),
                            label: format!("{name}{suffix}"),
                            url: url.to_string(),
                        });
                        if out.len() >= 8 {
                            return out;
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_without_a_vtt_of_its_own_falls_back_to_the_automatic_one() {
        let v = serde_json::json!({
            "subtitles": {
                "vi": [{ "ext": "srt", "url": "https://a/vi.srt" }],
                "en": [{ "ext": "vtt", "url": "https://a/en.vtt" }]
            },
            "automatic_captions": {
                "vi": [{ "ext": "vtt", "url": "https://a/vi-auto.vtt" }],
                "en": [{ "ext": "vtt", "url": "https://a/en-auto.vtt" }]
            }
        });
        let found: Vec<String> = extract_subtitles(&v).into_iter().map(|s| s.url).collect();
        assert_eq!(found, ["https://a/en.vtt", "https://a/vi-auto.vtt"]);
    }
    #[test]
    fn extract_stream_urls_handles_split_and_single_streams() {
        let split = serde_json::json!({
            "requested_formats": [
                { "url": "https://cdn/v1080.mp4", "vcodec": "avc1", "acodec": "none" },
                { "url": "https://cdn/a128.m4a", "vcodec": "none", "acodec": "mp4a" }
            ]
        });
        assert_eq!(
            extract_stream_urls(&split),
            Some((
                "https://cdn/v1080.mp4".into(),
                Some("https://cdn/a128.m4a".into())
            ))
        );
        let audio_only = serde_json::json!({
            "requested_formats": [
                { "url": "https://cdn/track.m4a", "vcodec": "none", "acodec": "mp4a" }
            ]
        });
        assert_eq!(
            extract_stream_urls(&audio_only),
            Some(("https://cdn/track.m4a".into(), None))
        );
        let single = serde_json::json!({ "url": "https://cdn/combined.mp4" });
        assert_eq!(
            extract_stream_urls(&single),
            Some(("https://cdn/combined.mp4".into(), None))
        );
    }

    #[test]
    fn ytdlp_headers_keep_origin_and_credentials_only() {
        let v = serde_json::json!({"requested_formats": [{"http_headers": {
            "User-Agent": "UA", "Accept": "text/html", "Accept-Language": "en-us",
            "Sec-Fetch-Mode": "navigate", "Origin": "https://site.example", "X-Token": "t",
        }}]});
        let mut h = extract_stream_headers(&v);
        h.sort();
        assert_eq!(
            h,
            vec![
                ("Origin".to_string(), "https://site.example".to_string()),
                ("X-Token".to_string(), "t".to_string()),
            ]
        );
    }

    #[test]
    fn drm_keys_are_spotted_in_playlists() {
        assert!(playlist_has_drm("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://drm\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n"));
        assert!(!playlist_has_drm(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://a/key\"\n0.ts\n"
        ));
        assert!(is_drm_protected(
            &serde_json::json!({"requested_formats": [{"has_drm": true}]}),
            "https://a/v.mp4",
            None,
            None
        ));
        assert!(!is_drm_protected(
            &serde_json::json!({}),
            "https://a/v.mp4",
            None,
            None
        ));
    }

    #[test]
    fn audio_without_a_named_codec_is_kept() {
        let v = serde_json::json!({"requested_formats": [
            {"url": "https://cdn/v.m3u8", "vcodec": "avc1.64002a", "acodec": "none"},
            {"url": "https://cdn/a.m3u8", "vcodec": "none"},
        ]});
        let (video, audio) = extract_stream_urls(&v).unwrap();
        assert_eq!(video, "https://cdn/v.m3u8");
        assert_eq!(audio.as_deref(), Some("https://cdn/a.m3u8"));
    }

    #[test]
    fn cookies_of_a_stream_become_one_header() {
        let v = serde_json::json!({ "requested_formats": [{
            "cookies": "sid=1.2; Domain=.site.example; Path=/; Expires=2113278422; bid=a=b; Domain=.site.example; Path=/; Secure; Expires=1",
            "http_headers": { "User-Agent": "UA" },
        }] });
        assert_eq!(
            extract_stream_headers(&v),
            [("Cookie".to_string(), "sid=1.2; bid=a=b".to_string())]
        );
        // The first format needs none, the second one does.
        let second = serde_json::json!({ "requested_formats": [
            { "cookies": "" }, { "cookies": r#"p="a\054b\"c"; Path=/"# },
        ] });
        assert_eq!(
            extract_stream_headers(&second),
            [("Cookie".to_string(), r#"p=a,b"c"#.to_string())]
        );
        let none = serde_json::json!({ "cookies": "", "http_headers": {} });
        assert!(extract_stream_headers(&none).is_empty());
    }
}
