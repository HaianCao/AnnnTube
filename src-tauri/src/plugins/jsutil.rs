//! The web APIs a JS extension gets on top of `annn`: `URL` and
//! `URLSearchParams`, `atob` / `btoa`, and `annn.base64` / `annn.crypto`.
//! QuickJS has none of them; the parsing and hashing run here in Rust, the
//! classes around them in `WEB_PRELUDE`.

use sha2::{Digest, Sha256};

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard or URL-safe base64, padded or not; spaces and line breaks are
/// skipped (as `atob` does).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.chars().filter(|c| !c.is_ascii_whitespace()) {
        if c == '=' {
            break;
        }
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            _ => return Err("The string to be decoded is not valid base64".into()),
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// `btoa`: a string of characters U+0000–U+00FF, one byte each, as base64.
pub fn btoa(text: &str) -> Result<String, String> {
    let bytes = text
        .chars()
        .map(|c| {
            u8::try_from(u32::from(c))
                .map_err(|_| "btoa() takes only characters U+0000–U+00FF".to_string())
        })
        .collect::<Result<Vec<u8>, String>>()?;
    Ok(base64_encode(&bytes))
}

/// `atob`: base64 to a string with one character per byte.
pub fn atob(text: &str) -> Result<String, String> {
    Ok(base64_decode(text)?.into_iter().map(char::from).collect())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// HMAC-SHA256 (RFC 2104) of `message` under `key`, as hex.
pub fn hmac_sha256_hex(key: &str, message: &str) -> String {
    const BLOCK: usize = 64;
    let mut k = if key.len() > BLOCK {
        Sha256::digest(key.as_bytes()).to_vec()
    } else {
        key.as_bytes().to_vec()
    };
    k.resize(BLOCK, 0);
    let pad = |byte: u8| k.iter().map(|b| b ^ byte).collect::<Vec<u8>>();
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message.as_bytes())
        .finalize();
    hex(&Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize())
}

/// A URL read as the WHATWG URL standard reads it (the `url` crate), against
/// `base` when given, as JSON with the parts a JS `URL` has.
pub fn url_parse(href: &str, base: &str) -> Result<String, String> {
    let invalid = || format!("Invalid URL: {href}");
    let url = if base.is_empty() {
        reqwest::Url::parse(href).map_err(|_| invalid())?
    } else {
        reqwest::Url::parse(base)
            .and_then(|b| b.join(href))
            .map_err(|_| invalid())?
    };
    let port = url.port().map(|p| p.to_string()).unwrap_or_default();
    let hostname = url.host_str().unwrap_or_default().to_string();
    let host = if port.is_empty() {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };
    let search = url.query().map(|q| format!("?{q}")).unwrap_or_default();
    let hash = url.fragment().map(|f| format!("#{f}")).unwrap_or_default();
    let href = url.as_str();
    // Everything before the query and fragment, to rebuild `href` from.
    let cut = href.find(['?', '#']).unwrap_or(href.len());
    serde_json::to_string(&serde_json::json!({
        "protocol": format!("{}:", url.scheme()),
        "username": url.username(),
        "password": url.password().unwrap_or_default(),
        "hostname": hostname,
        "port": port,
        "host": host,
        "origin": url.origin().ascii_serialization(),
        "pathname": url.path(),
        "search": search,
        "hash": hash,
        "pre": &href[..cut],
    }))
    .map_err(|e| e.to_string())
}

/// Runs after the `annn` prelude: the web classes, on the host functions
/// `urlParse`, `btoa`, `atob`, `b64enc`, `b64dec`, `sha256`, `hmac`.
pub const WEB_PRELUDE: &str = r##"
((host) => {
  const enc = (s) => encodeURIComponent(s).replace(/%20/g, "+");
  const dec = (s) => {
    s = s.replace(/\+/g, " ");
    try { return decodeURIComponent(s); } catch (_) { return s; }
  };
  class URLSearchParams {
    constructor(init) {
      this._list = [];
      this._onChange = null;
      if (init instanceof URLSearchParams) init = init._list;
      if (typeof init === "string") {
        for (const part of init.replace(/^\?/, "").split("&")) {
          if (!part) continue;
          const i = part.indexOf("=");
          this._list.push(i < 0 ? [dec(part), ""] : [dec(part.slice(0, i)), dec(part.slice(i + 1))]);
        }
      } else if (Array.isArray(init)) {
        for (const [k, v] of init) this._list.push([String(k), String(v)]);
      } else if (init && typeof init === "object") {
        for (const k of Object.keys(init)) this._list.push([k, String(init[k])]);
      }
    }
    _changed() { if (this._onChange) this._onChange(); }
    get size() { return this._list.length; }
    append(k, v) { this._list.push([String(k), String(v)]); this._changed(); }
    delete(k) { this._list = this._list.filter((e) => e[0] !== String(k)); this._changed(); }
    get(k) { const e = this._list.find((e) => e[0] === String(k)); return e ? e[1] : null; }
    getAll(k) { return this._list.filter((e) => e[0] === String(k)).map((e) => e[1]); }
    has(k) { return this._list.some((e) => e[0] === String(k)); }
    set(k, v) {
      k = String(k);
      const i = this._list.findIndex((e) => e[0] === k);
      if (i < 0) this._list.push([k, String(v)]);
      else this._list = this._list.filter((e, j) => e[0] !== k || j === i).map((e, j) => (j === i ? [k, String(v)] : e));
      this._changed();
    }
    sort() { this._list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this._changed(); }
    forEach(f, self) { for (const [k, v] of this._list) f.call(self, v, k, this); }
    *entries() { yield* this._list.map((e) => [e[0], e[1]]); }
    *keys() { for (const e of this._list) yield e[0]; }
    *values() { for (const e of this._list) yield e[1]; }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._list.map(([k, v]) => enc(k) + "=" + enc(v)).join("&"); }
  }
  class URL {
    constructor(url, base) {
      const p = JSON.parse(host.urlParse(String(url), base === undefined ? "" : String(base)));
      this._p = p;
      this._search = p.search;
      this._sp = new URLSearchParams(p.search);
      this._sp._onChange = () => {
        const s = this._sp.toString();
        this._search = s ? "?" + s : "";
      };
    }
    get href() { return this._p.pre + this._search + this._p.hash; }
    get protocol() { return this._p.protocol; }
    get username() { return this._p.username; }
    get password() { return this._p.password; }
    get host() { return this._p.host; }
    get hostname() { return this._p.hostname; }
    get port() { return this._p.port; }
    get origin() { return this._p.origin; }
    get pathname() { return this._p.pathname; }
    get search() { return this._search; }
    set search(v) {
      v = String(v).replace(/^\?/, "");
      this._search = v ? "?" + v : "";
      const sp = new URLSearchParams(v);
      this._sp._list = sp._list;
    }
    get searchParams() { return this._sp; }
    get hash() { return this._p.hash; }
    set hash(v) { v = String(v).replace(/^#/, ""); this._p.hash = v ? "#" + v : ""; }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(url, base) { try { new URL(url, base); return true; } catch (_) { return false; } }
  }
  const def = (name, value) =>
    Object.defineProperty(globalThis, name, { value, writable: false, configurable: false });
  def("URL", URL);
  def("URLSearchParams", URLSearchParams);
  def("btoa", (s) => host.btoa(String(s)));
  def("atob", (s) => host.atob(String(s)));
  return Object.freeze({
    base64: Object.freeze({
      encode: (s) => host.b64enc(String(s)),
      decode: (s) => host.b64dec(String(s)),
    }),
    crypto: Object.freeze({
      sha256: (s) => host.sha256(String(s)),
      hmacSha256: (key, s) => host.hmac(String(key), String(s)),
    }),
  });
})
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_vectors() {
        // RFC 4648, section 10.
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(plain.as_bytes()), coded);
            assert_eq!(base64_decode(coded).unwrap(), plain.as_bytes());
        }
        assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("-_8").unwrap(), [0xfb, 0xff]);
        assert!(base64_decode("Zm9v*").is_err());
        assert_eq!(btoa("\u{ff}a").unwrap(), "/2E=");
        assert!(btoa("ă").is_err());
        assert_eq!(atob("/2E=").unwrap(), "\u{ff}a");
    }

    #[test]
    fn hashes_match_the_standard_vectors() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // RFC 4231, test case 2.
        assert_eq!(
            hmac_sha256_hex("Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // A key longer than a block is hashed first.
        assert_eq!(
            hmac_sha256_hex(&"k".repeat(100), "msg"),
            "bd56a1782c2830e8abc6ed866a57a1230661e650b84c62f7ee3accc5fa5af491"
        );
    }

    #[test]
    fn urls_are_read_in_parts() {
        let v: serde_json::Value = serde_json::from_str(
            &url_parse("../b?q=1#top", "https://u:p@Ex.com:8443/a/c").unwrap(),
        )
        .unwrap();
        assert_eq!(v["hostname"], "ex.com");
        assert_eq!(v["host"], "ex.com:8443");
        assert_eq!(v["pathname"], "/b");
        assert_eq!(v["search"], "?q=1");
        assert_eq!(v["hash"], "#top");
        assert_eq!(v["origin"], "https://ex.com:8443");
        assert_eq!(v["pre"], "https://u:p@ex.com:8443/b");
        assert!(url_parse("not a url", "").is_err());
    }
}
