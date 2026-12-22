//! The account signed in to in the app, for a script source.
//!
//! A script asks for a request to be sent as the user (`account: true`) and
//! the app adds their cookies; the script is never given them. They go only to
//! the source's own `domains`, over https, whatever a redirect says.

use super::signin::SignInSite;
use std::sync::Arc;

struct AccountCookie {
    /// Without the leading dot.
    domain: String,
    /// Sent to subdomains too.
    subdomains: bool,
    path: String,
    /// Unix seconds; 0 for one without an expiry.
    expires: i64,
    name: String,
    value: String,
}

pub struct AccountCookies {
    site: Arc<SignInSite>,
    cookies: Vec<AccountCookie>,
}

impl AccountCookies {
    /// Reads the text of a cookie file, as `signin` keeps a session.
    pub(super) fn parse(site: Arc<SignInSite>, text: &str) -> Self {
        let cookies = text
            .lines()
            .filter_map(|line| {
                let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
                if line.starts_with('#') {
                    return None;
                }
                let f: Vec<&str> = line.split('\t').collect();
                let &[domain, subdomains, path, _secure, expires, name, value] = f.as_slice()
                else {
                    return None;
                };
                Some(AccountCookie {
                    domain: domain.trim_start_matches('.').to_ascii_lowercase(),
                    subdomains: subdomains == "TRUE",
                    path: path.into(),
                    expires: expires.parse().unwrap_or(0),
                    name: name.into(),
                    value: value.into(),
                })
            })
            .collect();
        AccountCookies { site, cookies }
    }

    /// The `Cookie` header for `url` at `now` (Unix seconds), if it may have one.
    pub(super) fn header(&self, url: &reqwest::Url, now: i64) -> Option<String> {
        let host = url.host_str()?;
        // Every cookie is treated as a secure one: plain http is for a test
        // server on this machine only.
        let safe = url.scheme() == "https" || crate::utils::is_local_http(url.as_str());
        if !safe || !self.site.owns(host) {
            return None;
        }
        let mut sent: Vec<&AccountCookie> = self
            .cookies
            .iter()
            .filter(|c| {
                (host == c.domain || (c.subdomains && host.ends_with(&format!(".{}", c.domain))))
                    && path_matches(url.path(), &c.path)
                    && (c.expires == 0 || c.expires > now)
            })
            .collect();
        // As browsers send them: the more specific path first.
        sent.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let line: Vec<String> = sent
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        (!line.is_empty()).then(|| line.join("; "))
    }
}

/// Whether a cookie set for `of` is sent with a request for `path` (RFC 6265).
fn path_matches(path: &str, of: &str) -> bool {
    path.strip_prefix(of)
        .is_some_and(|rest| rest.is_empty() || of.ends_with('/') || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_go_only_where_they_belong() {
        let site = Arc::new(SignInSite {
            id: "tube".into(),
            login_cookie: "SID".into(),
            domains: vec!["tube.test".into()],
        });
        let text = "# Netscape HTTP Cookie File\n\
            #HttpOnly_.tube.test\tTRUE\t/\tTRUE\t0\tSID\ta=b\n\
            www.tube.test\tFALSE\t/api\tTRUE\t100\tapi\t1\n\
            .tube.test\tTRUE\t/\tTRUE\t10\told\tx\n\
            .other.test\tTRUE\t/\tTRUE\t0\tno\tx\n\
            broken line\n";
        let account = AccountCookies::parse(site, text);
        let sent = |url: &str| account.header(&url.parse().unwrap(), 50);
        assert_eq!(sent("https://tube.test/").as_deref(), Some("SID=a=b"));
        assert_eq!(
            sent("https://www.tube.test/api/me").as_deref(),
            Some("api=1; SID=a=b")
        );
        assert_eq!(
            sent("https://www.tube.test/apis").as_deref(),
            Some("SID=a=b")
        );
        assert_eq!(sent("https://m.tube.test/api").as_deref(), Some("SID=a=b"));
        assert_eq!(sent("http://tube.test/"), None, "not in the clear");
        assert_eq!(sent("https://other.test/"), None, "not the source's");
        assert_eq!(sent("https://eviltube.test/"), None);
    }
}
