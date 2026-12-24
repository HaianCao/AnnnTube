//! The look a theme extension may give to subtitles. The app draws them; the
//! extension only says how, by numbers, names and plain colours, so nothing
//! can be loaded or run through it.

use serde::{Deserialize, Serialize};

/// Families of fonts every system has in some form. An extension cannot bring
/// its own.
const FONTS: [&str; 4] = ["sans", "soft", "serif", "mono"];

/// Lengths are in percent of the size of the text, which follows the window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    pub italic: bool,
    pub spacing: u8,
    pub color: String,
    /// The box behind the text, and the line around it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    pub radius: u8,
    /// The line around each letter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    pub outline_width: u8,
    /// Behind the letters: a shadow, or a glow when it is not moved down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    pub shadow_y: u8,
    pub shadow_blur: u8,
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
fn is_hex_colour(c: &str) -> bool {
    c.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

pub(super) fn validate(s: &SubtitleStyle) -> Result<(), String> {
    let colours = [
        ("color", Some(&s.color)),
        ("background", s.background.as_ref()),
        ("border", s.border.as_ref()),
        ("outline", s.outline.as_ref()),
        ("shadow", s.shadow.as_ref()),
    ];
    for (name, colour) in colours {
        if colour.is_some_and(|c| !is_hex_colour(c)) {
            return Err(format!("subtitles: {name} must be a colour like #ffcc00"));
        }
    }
    if s.font.as_ref().is_some_and(|f| !FONTS.contains(&&**f)) {
        return Err(format!("subtitles: font must be one of {FONTS:?}"));
    }
    if s.weight.is_some_and(|w| !(400..=900).contains(&w)) {
        return Err("subtitles: weight must be 400 to 900".into());
    }
    for (name, n, max) in [
        ("spacing", s.spacing, 20),
        ("radius", s.radius, 100),
        ("outline_width", s.outline_width, 20),
        ("shadow_y", s.shadow_y, 20),
        ("shadow_blur", s.shadow_blur, 80),
    ] {
        if n > max {
            return Err(format!("subtitles: {name} must be 0 to {max}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(style: serde_json::Value) -> Result<(), String> {
        validate(&serde_json::from_value(style).map_err(|e| e.to_string())?)
    }

    #[test]
    fn a_subtitle_style_is_only_colours_names_and_small_numbers() {
        check(serde_json::json!({ "color": "#fff" })).unwrap();
        check(serde_json::json!({
            "font": "serif", "weight": 700, "italic": true, "spacing": 2, "color": "#ffe9b8",
            "background": "#3a0d0acc", "border": "#e8b65a", "radius": 30, "outline": "#000",
            "outline_width": 12, "shadow": "#0008", "shadow_y": 6, "shadow_blur": 20
        }))
        .unwrap();
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "color": "url(https://x.example/a.png)" }),
            serde_json::json!({ "color": "#ggg" }),
            serde_json::json!({ "color": "#fff", "shadow": "red" }),
            serde_json::json!({ "color": "#fff", "font": "Papyrus" }),
            serde_json::json!({ "color": "#fff", "weight": 5000 }),
            serde_json::json!({ "color": "#fff", "outline_width": 90 }),
            serde_json::json!({ "color": "#fff", "radius": -1 }),
        ] {
            assert!(check(bad.clone()).is_err(), "{bad}");
        }
    }
}
