//! Optional media details shared by every source (yt-dlp, JS plugins, saved history).
//!
//! Every field is optional: a platform that does not provide a value leaves it empty
//! and the UI simply does not show it. Nothing here fetches data; it only reads what
//! a plugin or the engine already returned.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MediaDetails {
    /// Full description on resolve, a short snippet in search results.
    #[serde(default)]
    pub description: Option<String>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`: only as precise as the source.
    #[serde(default)]
    pub upload_date: Option<String>,
    #[serde(default)]
    pub view_count: Option<u64>,
    #[serde(default)]
    pub like_count: Option<u64>,
    #[serde(default)]
    pub comment_count: Option<u64>,
    #[serde(default)]
    pub channel_url: Option<String>,
    #[serde(default)]
    pub channel_verified: bool,
    #[serde(default)]
    pub channel_followers: Option<u64>,
    /// `is_live`, `is_upcoming`, `was_live` or `post_live`; empty for ordinary videos.
    #[serde(default)]
    pub live_status: Option<String>,
    #[serde(default)]
    pub concurrent_viewers: Option<u64>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub language: Option<String>,
}

pub const SNIPPET_CHARS: usize = 300;
pub const DESCRIPTION_CHARS: usize = 4000;

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn valid_ymd(y: i64, m: u32, d: u32) -> bool {
    if !(1000..=9999).contains(&y) || !(1..=12).contains(&m) {
        return false;
    }
    let days = match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days).contains(&d)
}

/// Normalizes the date shapes sources use (`20261208`, `2026-12-08T00:00:00Z`,
/// `2026-12`, `1916`) to `YYYY[-MM[-DD]]`. Anything else is dropped.
pub fn normalize_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    // The slices below count bytes; a date has nothing but ASCII.
    if !s.is_ascii() {
        return None;
    }
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    let num = |x: &str| x.parse::<i64>().ok();
    if s.len() == 8 && digits(s) {
        let (y, m, d) = (num(&s[0..4])?, num(&s[4..6])? as u32, num(&s[6..8])? as u32);
        return valid_ymd(y, m, d).then(|| format!("{y:04}-{m:02}-{d:02}"));
    }
    let b = s.as_bytes();
    if s.len() >= 10
        && b[4] == b'-'
        && b[7] == b'-'
        && digits(&s[0..4])
        && digits(&s[5..7])
        && digits(&s[8..10])
    {
        let (y, m, d) = (
            num(&s[0..4])?,
            num(&s[5..7])? as u32,
            num(&s[8..10])? as u32,
        );
        return valid_ymd(y, m, d).then(|| s[0..10].to_string());
    }
    if s.len() == 7 && b[4] == b'-' && digits(&s[0..4]) && digits(&s[5..7]) {
        let (y, m) = (num(&s[0..4])?, num(&s[5..7])? as u32);
        return valid_ymd(y, m, 1).then(|| s.to_string());
    }
    if s.len() == 4 && digits(s) {
        let y = num(s)?;
        return valid_ymd(y, 1, 1).then(|| s.to_string());
    }
    None
}

/// UTC calendar date of a Unix timestamp (seconds), as `YYYY-MM-DD`.
pub fn date_from_timestamp(secs: i64) -> Option<String> {
    // Howard Hinnant's days-to-civil algorithm.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    valid_ymd(y, m, d).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// Reads a count that may arrive as a number or a numeric string.
fn count(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        }),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn text(v: &Value, max: usize) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(max).collect())
}

pub fn http_url(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string())
        .filter(|s| crate::utils::is_web_link(s) && s.len() <= 2048)
}

pub fn live_status(raw: Option<&str>) -> Option<String> {
    match raw? {
        s @ ("is_live" | "is_upcoming" | "was_live" | "post_live") => Some(s.to_string()),
        _ => None,
    }
}

/// Details from a yt-dlp info dict: a flat search entry or a full
/// `--dump-single-json`. `channel_rules`: see `ChannelRule`.
pub fn from_ytdlp(
    v: &Value,
    description_chars: usize,
    channel_rules: &[super::registry::ChannelRule],
) -> MediaDetails {
    let upload_date = v["upload_date"]
        .as_str()
        .and_then(normalize_date)
        .or_else(|| v["release_date"].as_str().and_then(normalize_date))
        .or_else(|| {
            v["timestamp"]
                .as_i64()
                .or_else(|| v["release_timestamp"].as_i64())
                .and_then(date_from_timestamp)
        });
    let live = live_status(v["live_status"].as_str())
        .or_else(|| (v["is_live"].as_bool() == Some(true)).then(|| "is_live".to_string()));
    let dim = |k: &str| {
        count(&v[k])
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
    };
    MediaDetails {
        description: text(&v["description"], description_chars),
        upload_date,
        view_count: count(&v["view_count"]),
        like_count: count(&v["like_count"]),
        comment_count: count(&v["comment_count"]),
        channel_url: http_url(if channel_rules.is_empty() {
            v["channel_url"]
                .as_str()
                .or_else(|| v["uploader_url"].as_str())
                .map(String::from)
        } else {
            super::registry::channel_link(channel_rules, v)
        }),
        channel_verified: v["channel_is_verified"].as_bool().unwrap_or(false),
        channel_followers: count(&v["channel_follower_count"]),
        concurrent_viewers: if live.as_deref() == Some("is_live") {
            count(&v["concurrent_view_count"])
        } else {
            None
        },
        live_status: live,
        width: dim("width"),
        height: dim("height"),
        categories: v["categories"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| text(x, 60)).take(5).collect())
            .unwrap_or_default(),
        language: text(&v["language"], 16),
    }
}

fn looks_like_stats(segment: &str) -> bool {
    let s = segment.trim().to_lowercase();
    s.chars().next().is_some_and(|c| c.is_ascii_digit())
        && ["views", "view", "reactions", "lượt xem", "cảm xúc", "plays"]
            .iter()
            .any(|w| s.contains(w))
}

/// Strips counters some platforms put in titles, e.g. Facebook's
/// `"91K views · 3.2K reactions | <text> | <page name>"`.
pub fn clean_title(title: &str, uploader: Option<&str>) -> String {
    let mut t = title.trim();
    if let Some((head, rest)) = t.split_once(" | ") {
        if looks_like_stats(head) && !rest.trim().is_empty() {
            t = rest.trim();
        }
    }
    if let Some(up) = uploader.map(str::trim).filter(|u| !u.is_empty()) {
        if let Some(stripped) = t.strip_suffix(up).and_then(|x| x.strip_suffix(" | ")) {
            if !stripped.trim().is_empty() {
                t = stripped.trim();
            }
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_source_dates() {
        assert_eq!(normalize_date("2026-12-あ"), None);
        assert_eq!(normalize_date("20261208").as_deref(), Some("2026-12-08"));
        assert_eq!(
            normalize_date("2025-09-24T00:00:00Z").as_deref(),
            Some("2025-09-24")
        );
        assert_eq!(normalize_date("2026-02").as_deref(), Some("2026-02"));
        assert_eq!(normalize_date("1916").as_deref(), Some("1916"));
        for bad in ["", "20261340", "2026-02-30", "abc", "12/08/2026", "0999"] {
            assert_eq!(normalize_date(bad), None, "{bad}");
        }
    }

    #[test]
    fn converts_timestamps_to_dates() {
        assert_eq!(date_from_timestamp(0).as_deref(), Some("1970-01-01"));
        assert_eq!(
            date_from_timestamp(1_796_720_439).as_deref(),
            Some("2026-12-08")
        );
        assert_eq!(
            date_from_timestamp(951_782_400).as_deref(),
            Some("2000-02-29")
        );
    }

    #[test]
    fn reads_youtube_search_entry() {
        let v = json!({
            "title": "x", "duration": 1911, "view_count": 454972,
            "channel": "Mèo Review Phim", "channel_is_verified": true,
            "channel_url": "https://www.youtube.com/channel/UCI3",
            "description": "  [Review Phim] mô tả  ",
            "live_status": null, "upload_date": null, "timestamp": null
        });
        let d = from_ytdlp(&v, SNIPPET_CHARS, &[]);
        assert_eq!(d.view_count, Some(454_972));
        assert!(d.channel_verified);
        assert_eq!(
            d.channel_url.as_deref(),
            Some("https://www.youtube.com/channel/UCI3")
        );
        assert_eq!(d.description.as_deref(), Some("[Review Phim] mô tả"));
        assert_eq!(d.upload_date, None);
        assert_eq!(d.live_status, None);
    }

    #[test]
    fn reads_live_and_full_metadata() {
        let live = from_ytdlp(
            &json!({"live_status": "is_live", "concurrent_view_count": "8594"}),
            SNIPPET_CHARS,
            &[],
        );
        assert_eq!(live.live_status.as_deref(), Some("is_live"));
        assert_eq!(live.concurrent_viewers, Some(8594));

        let full = from_ytdlp(
            &json!({
                "upload_date": "20261208", "like_count": 604, "comment_count": 13,
                "channel_follower_count": 153000, "width": 1920, "height": 1080,
                "categories": ["People & Blogs"], "language": "vi",
                "live_status": "not_live", "uploader_url": "javascript:alert(1)"
            }),
            DESCRIPTION_CHARS,
            &[],
        );
        assert_eq!(full.upload_date.as_deref(), Some("2026-12-08"));
        assert_eq!((full.like_count, full.comment_count), (Some(604), Some(13)));
        assert_eq!(full.channel_followers, Some(153_000));
        assert_eq!((full.width, full.height), (Some(1920), Some(1080)));
        assert_eq!(full.categories, vec!["People & Blogs"]);
        assert_eq!(full.live_status, None);
        assert_eq!(
            full.channel_url, None,
            "only http(s) channel links are kept"
        );

        let fb = from_ytdlp(&json!({"timestamp": 1_796_730_870}), SNIPPET_CHARS, &[]);
        assert_eq!(fb.upload_date.as_deref(), Some("2026-12-08"));
    }

    #[test]
    fn cleans_facebook_titles() {
        let raw = "91K views · 3.2K reactions | P1- TỔ ĐỘI KÌ QUẶC: NHẬT KÝ | Gù Team";
        assert_eq!(
            clean_title(raw, Some("Gù Team")),
            "P1- TỔ ĐỘI KÌ QUẶC: NHẬT KÝ"
        );
        assert_eq!(
            clean_title(raw, None),
            "P1- TỔ ĐỘI KÌ QUẶC: NHẬT KÝ | Gù Team"
        );
        // Ordinary titles with a pipe stay as they are.
        assert_eq!(
            clean_title("Tập 1 | Phim hay", Some("Kênh")),
            "Tập 1 | Phim hay"
        );
        assert_eq!(clean_title("Gù Team", Some("Gù Team")), "Gù Team");
    }
}
