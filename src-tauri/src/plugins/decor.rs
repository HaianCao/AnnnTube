//! What a theme may add besides its colours: pictures that fall, stand at set
//! places or pass by. All of it is data: the app moves the pictures, and shows
//! them as images, which can neither run nor load anything.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_ART: usize = 16;
const MAX_ART_BYTES: usize = 128 * 1024;
const MAX_ALL_ART_BYTES: usize = 320 * 1024;
const PLACES: [&str; 8] = [
    "logo",
    "topbar",
    "sidebar",
    "ground",
    "window-top-left",
    "window-top-right",
    "window-bottom-left",
    "window-bottom-right",
];
const MOTIONS: [&str; 5] = ["none", "sway", "bob", "glow", "turn"];

/// See `src/decor.ts`, which draws it, for what each field means.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ThemeDecor {
    pub art: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub particles: Vec<Particles>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passers: Vec<Passer>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Particles {
    pub art: Vec<String>,
    pub count: i32,
    pub size: [i32; 2],
    pub speed: [i32; 2],
    #[serde(default)]
    pub sway: i32,
    #[serde(default)]
    pub spin: i32,
    #[serde(default = "default_opacity")]
    pub opacity: [i32; 2],
    #[serde(default)]
    pub front: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub art: String,
    pub place: String,
    pub size: i32,
    #[serde(default = "middle")]
    pub x: i32,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default = "no_motion")]
    pub motion: String,
    #[serde(default)]
    pub tap: bool,
    #[serde(default = "opaque")]
    pub opacity: i32,
    #[serde(default = "middle")]
    pub y: i32,
    #[serde(default)]
    pub spread: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<[i32; 2]>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Passer {
    pub art: String,
    pub size: i32,
    pub seconds: [i32; 2],
    pub every: [i32; 2],
    pub top: [i32; 2],
}

fn default_opacity() -> [i32; 2] {
    [60, 100]
}
fn middle() -> i32 {
    50
}
fn opaque() -> i32 {
    100
}
fn no_motion() -> String {
    "none".into()
}

/// Whether an SVG is a plain picture of at most `max` bytes.
pub(super) fn is_plain_svg(svg: &str, max: usize) -> bool {
    let trimmed = svg.trim();
    let lower = trimmed.to_lowercase();
    trimmed.starts_with("<svg")
        && trimmed.len() <= max
        && !["<script", "javascript:", "foreignobject"]
            .iter()
            .any(|bad| lower.contains(bad))
}

fn within(what: &str, n: i32, min: i32, max: i32) -> Result<(), String> {
    if (min..=max).contains(&n) {
        Ok(())
    } else {
        Err(format!("decor: {what} must be {min} to {max}"))
    }
}

fn range(what: &str, [a, b]: [i32; 2], min: i32, max: i32) -> Result<(), String> {
    within(what, a, min, max)?;
    within(what, b, min, max)?;
    if a > b {
        return Err(format!("decor: {what} must go from low to high"));
    }
    Ok(())
}

/// Keeps a theme from slowing the app down or covering it: how many pictures
/// there are, how large they get and where they may be.
pub(super) fn validate(d: &ThemeDecor) -> Result<(), String> {
    if d.art.is_empty() || d.art.len() > MAX_ART {
        return Err(format!("decor: 1 to {MAX_ART} pictures"));
    }
    for (name, svg) in &d.art {
        let named = (1..=24).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !named || !is_plain_svg(svg, MAX_ART_BYTES) {
            return Err(format!("decor: picture '{name}' is invalid or unsafe"));
        }
    }
    if d.art.values().map(String::len).sum::<usize>() > MAX_ALL_ART_BYTES {
        return Err("decor: the pictures are too large".into());
    }
    let known = |name: &String| {
        if d.art.contains_key(name) {
            Ok(())
        } else {
            Err(format!("decor: there is no picture '{name}'"))
        }
    };
    if d.particles.len() > 4 || d.pieces.len() > 12 || d.passers.len() > 3 {
        return Err("decor: at most 4 particles, 12 pieces and 3 passers".into());
    }
    for p in &d.particles {
        if p.art.is_empty() {
            return Err("decor: particles need a picture".into());
        }
        p.art.iter().try_for_each(known)?;
        within("count", p.count, 1, 80)?;
        range("particle size", p.size, 2, 64)?;
        range("speed", p.speed, -200, 200)?;
        within("sway", p.sway, 0, 100)?;
        within("spin", p.spin, 0, 360)?;
        range("opacity", p.opacity, 0, 100)?;
    }
    let mut corners = std::collections::HashSet::new();
    for p in &d.pieces {
        known(&p.art)?;
        if p.place.starts_with("window-") && !corners.insert(&p.place) {
            return Err("decor: one picture for each corner of the window".into());
        }
        if !PLACES.contains(&p.place.as_str()) || !MOTIONS.contains(&p.motion.as_str()) {
            return Err(format!("decor: unknown place or motion of '{}'", p.art));
        }
        let largest = match p.place.as_str() {
            "logo" | "topbar" => 32,
            _ => 240,
        };
        within("piece size", p.size, 4, largest)?;
        within("x", p.x, 0, 100)?;
        within("y", p.y, 0, 100)?;
        within("spread", p.spread, 0, 400)?;
        for at in p.root.into_iter().flatten() {
            within("root", at, 0, 100)?;
        }
        if p.spread > 0 && p.place != "sidebar" {
            return Err("decor: only a picture in the sidebar can spread".into());
        }
        within("opacity", p.opacity, 0, 100)?;
    }
    for p in &d.passers {
        known(&p.art)?;
        within("passer size", p.size, 8, 160)?;
        range("seconds", p.seconds, 4, 120)?;
        range("every", p.every, 5, 3600)?;
        range("top", p.top, 0, 90)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decor(change: impl Fn(&mut serde_json::Value)) -> Result<(), String> {
        let mut v = serde_json::json!({
            "art": { "leaf": "<svg xmlns='http://www.w3.org/2000/svg'/>" },
            "particles": [{ "art": ["leaf"], "count": 20, "size": [6, 14], "speed": [20, 50] }],
            "pieces": [{ "art": "leaf", "place": "sidebar", "size": 120, "motion": "sway", "tap": true }],
            "passers": [{ "art": "leaf", "size": 60, "seconds": [10, 20], "every": [30, 60], "top": [10, 40] }]
        });
        change(&mut v);
        validate(&serde_json::from_value(v).map_err(|e| e.to_string())?)
    }

    #[test]
    fn a_theme_can_only_decorate_within_limits() {
        decor(|_| {}).unwrap();
        let refused: [fn(&mut serde_json::Value); 12] = [
            |v| v["art"]["leaf"] = "<svg><script>x</script></svg>".into(),
            |v| v["art"]["leaf"] = format!("<svg>{}</svg>", " ".repeat(MAX_ART_BYTES)).into(),
            |v| v["art"]["Bad name"] = "<svg/>".into(),
            |v| v["particles"][0]["art"][0] = "gone".into(),
            |v| v["particles"][0]["count"] = 5000.into(),
            |v| v["particles"][0]["size"] = serde_json::json!([20, 10]),
            |v| v["pieces"][0]["place"] = "player".into(),
            |v| v["pieces"][0]["y"] = 500.into(),
            |v| v["pieces"][0]["spread"] = 900.into(),
            |v| v["pieces"][0]["root"] = serde_json::json!([50, 120]),
            |v| {
                v["pieces"][0]["place"] = "window-top-left".into();
                let twice = v["pieces"][0].clone();
                v["pieces"].as_array_mut().unwrap().push(twice);
            },
            |v| v["passers"][0]["every"] = serde_json::json!([0, 1]),
        ];
        for (i, change) in refused.into_iter().enumerate() {
            assert!(decor(change).is_err(), "{i}");
        }
    }
}
