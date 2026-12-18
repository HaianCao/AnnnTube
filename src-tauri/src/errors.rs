//! Messages the user reads, as codes the interface translates.
//!
//! A command fails with a `String`, which the interface shows. For a message
//! meant for the user that string is a small JSON object,
//! `{"err":"download.failed","p":{"detail":"…"}}`: the interface looks up
//! `err.download.failed` in the language in use (a language pack included)
//! and fills in the parameters. A parameter may itself be such a code, so a
//! message can carry the one it wraps. Anything else (a system error, text
//! from an extension) is shown as it is.
//!
//! Messages for extension authors (a manifest field that is not valid, a
//! script using the sandbox wrongly) stay plain English: they name fields
//! and functions, and come inside a coded message where users meet them.

use std::fmt::Display;

/// The coded message for `key` with its parameters; see the module docs.
pub fn coded(key: &str, params: &[(&str, &dyn Display)]) -> String {
    let p: serde_json::Map<String, serde_json::Value> = params
        .iter()
        .map(|(k, v)| (k.to_string(), serde_json::Value::String(v.to_string())))
        .collect();
    serde_json::json!({ "err": key, "p": p }).to_string()
}

/// The key of a coded message, if `message` is one.
#[cfg(test)]
pub fn code_of(message: &str) -> Option<String> {
    if !message.starts_with("{\"err\":") {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(message)
        .ok()?
        .get("err")?
        .as_str()
        .map(String::from)
}

/// `err!("key", name = value, …)`: a coded message (see `errors`).
#[macro_export]
macro_rules! err {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::errors::coded(
            $key,
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_carry_their_code_and_parameters() {
        let e = "disk full";
        let m = crate::err!("download.failed", detail = e);
        let v: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(v["err"], "download.failed");
        assert_eq!(v["p"]["detail"], "disk full");
        assert_eq!(code_of(&m).as_deref(), Some("download.failed"));
        assert_eq!(code_of("Could not start ffmpeg"), None);
        // A wrapped message stays readable as a code of its own.
        let outer = crate::err!("search.failed", source = "YouTube", detail = m);
        let v: serde_json::Value = serde_json::from_str(&outer).unwrap();
        assert_eq!(
            code_of(v["p"]["detail"].as_str().unwrap()).as_deref(),
            Some("download.failed")
        );
        assert_eq!(
            crate::err!("download.cancelled"),
            r#"{"err":"download.cancelled","p":{}}"#
        );
    }
}
