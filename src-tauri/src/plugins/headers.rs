//! Extra request headers a source needs for its streams, and where they may go.
//!
//! An extension (its manifest's `stream_headers`, or a JS `resolve()` returning
//! `headers`) and yt-dlp (a format's `http_headers`) can ask for headers the
//! proxy then sends when fetching that stream. Only a short list is allowed:
//! headers that describe the request (`Origin`, `Accept`, `Accept-Language`)
//! go to every address of the stream; credentials (`Cookie`, `Authorization`,
//! any `X-…`) go only to the extension's own domains and the stream's hosts.
//! Everything else (`Host`, `Range`, `Connection`, …) belongs to the proxy.

use std::collections::BTreeMap;

pub const MAX_HEADERS: usize = 12;
const MAX_VALUE: usize = 4096;
const OPEN: &[&str] = &["origin", "accept", "accept-language"];
const CREDENTIAL: &[&str] = &["cookie", "authorization"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Sent to every address of the stream.
    Open,
    /// Sent only to the extension's domains and the stream's own hosts.
    Credential,
}

pub fn kind(name: &str) -> Option<Kind> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n.len() > 64 || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    if OPEN.contains(&n.as_str()) {
        Some(Kind::Open)
    } else if CREDENTIAL.contains(&n.as_str()) || (n.starts_with("x-") && n.len() > 2) {
        Some(Kind::Credential)
    } else {
        None
    }
}

fn valid_value(v: &str) -> bool {
    v.len() <= MAX_VALUE && !v.chars().any(|c| c.is_control())
}

/// Checks a manifest's `stream_headers`, refusing what is not allowed so the
/// author learns of it at install time instead of it being dropped silently.
pub fn validate(map: &BTreeMap<String, String>) -> Result<(), String> {
    if map.len() > MAX_HEADERS {
        return Err(format!("stream_headers tối đa {MAX_HEADERS} header"));
    }
    for (name, value) in map {
        if kind(name).is_none() {
            return Err(format!(
                "stream_headers không cho phép header '{name}' (chỉ Origin, Accept, Accept-Language, Cookie, Authorization, X-…)"
            ));
        }
        if !valid_value(value) {
            return Err(format!("Giá trị của header '{name}' không hợp lệ"));
        }
    }
    Ok(())
}

/// Keeps the allowed headers, later ones replacing earlier ones of the same
/// name, at most `MAX_HEADERS`. For headers coming from a script or yt-dlp,
/// where a bad one is dropped rather than failing playback.
pub fn clean<I>(headers: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let name = name.trim().to_string();
        if kind(&name).is_none() || !valid_value(&value) {
            continue;
        }
        out.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        out.push((name, value));
    }
    out.truncate(MAX_HEADERS);
    out
}

/// Whether `host` is one of `domains` or below one of them.
pub fn host_allowed(host: &str, domains: &[String]) -> bool {
    let host = host.trim().to_ascii_lowercase();
    domains.iter().any(|d| {
        let d = d.trim().to_ascii_lowercase();
        !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
    })
}

pub fn host_of(url: &str) -> Option<String> {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// The headers of `headers` that may go to `url`.
pub fn for_url<'a>(
    headers: &'a [(String, String)],
    credential_hosts: &[String],
    url: &str,
) -> Vec<&'a (String, String)> {
    let cred_ok = host_of(url).is_some_and(|h| host_allowed(&h, credential_hosts));
    headers
        .iter()
        .filter(|(n, _)| match kind(n) {
            Some(Kind::Open) => true,
            Some(Kind::Credential) => cred_ok,
            None => false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_headers_pass() {
        assert_eq!(kind("Origin"), Some(Kind::Open));
        assert_eq!(kind("cookie"), Some(Kind::Credential));
        assert_eq!(kind("X-Api-Key"), Some(Kind::Credential));
        for bad in [
            "Host",
            "Range",
            "Connection",
            "Referer",
            "User-Agent",
            "X-",
            "Bad Name",
            "",
        ] {
            assert_eq!(kind(bad), None, "{bad}");
        }
        let mut ok = BTreeMap::new();
        ok.insert("Origin".to_string(), "https://example.com".to_string());
        assert!(validate(&ok).is_ok());
        ok.insert("Host".to_string(), "evil".to_string());
        assert!(validate(&ok).is_err());
        let mut newline = BTreeMap::new();
        newline.insert("Cookie".to_string(), "a=1\r\nHost: evil".to_string());
        assert!(validate(&newline).is_err());
    }

    #[test]
    fn cleaning_drops_bad_ones_and_keeps_the_last_of_a_name() {
        let out = clean(vec![
            ("Origin".into(), "https://a".into()),
            ("Range".into(), "bytes=0-".into()),
            ("origin".into(), "https://b".into()),
            ("Cookie".into(), "x\ny".into()),
        ]);
        assert_eq!(out, vec![("origin".to_string(), "https://b".to_string())]);
    }

    #[test]
    fn credentials_only_reach_allowed_hosts() {
        let h = vec![
            ("Origin".to_string(), "https://site.com".to_string()),
            ("Cookie".to_string(), "s=1".to_string()),
        ];
        let hosts = vec!["site.com".to_string()];
        assert_eq!(for_url(&h, &hosts, "https://cdn.site.com/a.ts").len(), 2);
        let other = for_url(&h, &hosts, "https://evil.com/a.ts");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].0, "Origin");
        assert!(!host_allowed("notsite.com", &hosts));
    }
}
