//! Decrypts encrypted HLS segments for the player.
//!
//! WebView2 plays AES-128 playlists whose segments are MPEG-TS, but fails on
//! fragmented MP4 ones (`#EXT-X-MAP`), which it plays only in the clear. For
//! those the proxy (server.rs) leaves the key out of the playlist and names
//! it in each segment's address, then hands the segment out decrypted. This
//! is plain HLS encryption, whose key any player is given; DRM is not touched.
//!
//! Also picks what to download from a master playlist (`best_streams`).

use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};

/// The key of a segment, as its playlist gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentKey {
    pub uri: String,
    /// None: the segment's number in the playlist is the IV.
    pub iv: Option<u128>,
}

/// The value of `name` in a tag's attribute list, without its quotes.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag.split_once(':')?.1;
    loop {
        let (key, after) = rest.split_once('=')?;
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, next) = quoted.split_once('"')?;
                (value, next.strip_prefix(',').unwrap_or(next))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if key.trim() == name {
            return Some(value.trim());
        }
        rest = next;
    }
}

/// Reads an IV written in hexadecimal, with or without `0x`.
pub fn parse_iv(raw: &str) -> Option<u128> {
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    u128::from_str_radix(hex, 16).ok()
}

/// What an `#EXT-X-KEY` line says of the segments after it: no encryption
/// (`Ok(None)`), a key we can use, or something else (`Err`).
fn parse_key(line: &str) -> Result<Option<SegmentKey>, ()> {
    match attribute(line, "METHOD") {
        Some("NONE") => Ok(None),
        Some("AES-128") if attribute(line, "KEYFORMAT").is_none_or(|f| f == "identity") => {
            let uri = attribute(line, "URI").ok_or(())?.to_string();
            let iv = match attribute(line, "IV") {
                Some(raw) => Some(parse_iv(raw).ok_or(())?),
                None => None,
            };
            Ok(Some(SegmentKey { uri, iv }))
        }
        _ => Err(()),
    }
}

/// For a playlist the player cannot decrypt itself, the key and IV of each
/// line that is a segment or names an init section (`None` on the others).
/// None for a playlist to leave as it is.
pub fn segment_keys(body: &str) -> Option<Vec<Option<(String, u128)>>> {
    if !body.contains("#EXT-X-MAP") || !body.contains("METHOD=AES-128") {
        return None;
    }
    let mut key: Option<SegmentKey> = None;
    let mut sequence: u128 = 0;
    let mut out = Vec::new();
    for line in body.lines().map(str::trim) {
        let mut found = None;
        if line.starts_with("#EXT-X-KEY") {
            key = parse_key(line).ok()?;
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            // Parts of one file: not decrypted here.
            return None;
        } else if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = n.trim().parse().ok()?;
        } else if line.starts_with("#EXT-X-MAP") {
            // One after a key is encrypted too, and then the IV must be given.
            found = key.as_ref().and_then(|k| Some((k.uri.clone(), k.iv?)));
        } else if !line.is_empty() && !line.starts_with('#') {
            found = key
                .as_ref()
                .map(|k| (k.uri.clone(), k.iv.unwrap_or(sequence)));
            sequence += 1;
        }
        out.push(found);
    }
    Some(out)
}

/// The address of the best picture in a master playlist, and of the sound that
/// goes with it when that is a stream of its own. None for a playlist that
/// lists segments itself.
pub fn best_streams(master: &str) -> Option<(String, Option<String>)> {
    let lines: Vec<&str> = master.lines().map(str::trim).collect();
    let mut best: Option<((u64, u64), &str, &str)> = None;
    for (n, tag) in lines.iter().enumerate() {
        if !tag.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let Some(uri) = lines[n + 1..]
            .iter()
            .find(|l| !l.is_empty() && !l.starts_with('#'))
        else {
            continue;
        };
        let pixels = attribute(tag, "RESOLUTION")
            .and_then(|r| r.split_once(['x', 'X']))
            .and_then(|(w, h)| Some(w.parse::<u64>().ok()?.saturating_mul(h.parse().ok()?)))
            .unwrap_or(0);
        let rate = attribute(tag, "BANDWIDTH")
            .and_then(|b| b.parse().ok())
            .unwrap_or(0);
        if best.is_none_or(|(size, ..)| (pixels, rate) > size) {
            best = Some(((pixels, rate), tag, uri));
        }
    }
    let (_, tag, uri) = best?;
    let sound = attribute(tag, "AUDIO").and_then(|group| {
        let mut sounds = lines.iter().filter(|l| {
            l.starts_with("#EXT-X-MEDIA:")
                && attribute(l, "TYPE") == Some("AUDIO")
                && attribute(l, "GROUP-ID") == Some(group)
        });
        let first = sounds.clone().next();
        let chosen = sounds
            .find(|l| attribute(l, "DEFAULT") == Some("YES"))
            .or(first)?;
        // Without an address, the sound is in the picture's own stream.
        attribute(chosen, "URI").map(String::from)
    });
    Some((uri.to_string(), sound))
}

/// Segments that stay: players start three from the end.
const LEAST_SEGMENTS: usize = 3;

/// The playlist of a live stream without its newest `secs` seconds, or less
/// if few segments would be left. None for a playlist that is no such one.
pub fn held_back(body: &str, secs: f64) -> Option<String> {
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let is = |tag: &str| lines.iter().any(|l| l.starts_with(tag));
    if is("#EXT-X-ENDLIST") || is("#EXT-X-STREAM-INF") {
        return None;
    }
    // Where each segment ends, and how long it is.
    let mut segments = Vec::new();
    let mut length = None;
    for (n, line) in lines.iter().enumerate() {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            length = rest.split(',').next()?.trim().parse::<f64>().ok();
        } else if !line.is_empty() && !line.starts_with('#') {
            segments.push((n, length.take()?));
        }
    }
    let mut left = secs;
    while segments.len() > LEAST_SEGMENTS && left > 0.0 {
        left -= segments.pop()?.1;
    }
    let (end, _) = segments.last()?;
    // Parts of segments are for players close to the newest one.
    let early = ["PART", "PRELOAD-HINT", "SERVER-CONTROL", "RENDITION-REPORT"];
    let kept = lines[..=*end].iter().filter(|l| {
        !l.strip_prefix("#EXT-X-")
            .is_some_and(|tag| early.iter().any(|e| tag.starts_with(e)))
    });
    Some(kept.flat_map(|l| [*l, "\n"]).collect())
}

/// The playlist from the segment on that holds `at`, and where that one
/// starts, both in seconds from the start of the playlist. None for one that
/// lists no segments, is still growing or cannot be cut.
///
/// ffmpeg told to seek goes by the times inside the segments. Where those
/// start anew half way, as in a video put together from several, it throws
/// away everything up to a moment that may never come.
pub fn from_segment(body: &str, at: f64) -> Option<(f64, String)> {
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    if !lines.contains(&"#EXT-X-ENDLIST") {
        return None;
    }
    // Where the lines of each segment begin and end, and how long it is.
    let mut segments = Vec::new();
    let (mut begin, mut length) = (None, None);
    for (n, line) in lines.iter().enumerate() {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            begin = begin.or(Some(n));
            length = rest.split(',').next()?.trim().parse::<f64>().ok();
        } else if !line.is_empty() && !line.starts_with('#') {
            segments.push((begin.take()?, n, length.take()?));
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            begin = begin.or(Some(n));
        }
    }
    let mut start = 0.0;
    let mut left = 0;
    // Close to its end is as good as the next one.
    while left + 1 < segments.len() && at >= start + segments[left].2 - 0.02 {
        start += segments[left].2;
        left += 1;
    }
    let (first, first_address, _) = *segments.get(left)?;
    // A range without a place goes on after the last one.
    let bare = |l: &&&str| l.starts_with("#EXT-X-BYTERANGE") && !l.contains('@');
    if left > 0 && lines[first..first_address].iter().any(|l| bare(&l)) {
        return None;
    }
    let sequence = "#EXT-X-MEDIA-SEQUENCE:";
    let number = lines.iter().find_map(|l| l.strip_prefix(sequence));
    let number: u64 = number.map_or(Some(0), |n| n.trim().parse().ok())?;
    let mut out = format!("#EXTM3U\n{sequence}{}\n", number + left as u64);
    let mut before = segments[..left].iter().peekable();
    for (n, line) in lines.iter().enumerate() {
        while before.next_if(|(_, to, _)| *to < n).is_some() {}
        let left_out = before.peek().is_some_and(|(from, ..)| *from <= n)
            && !line.starts_with("#EXT-X-KEY")
            && !line.starts_with("#EXT-X-MAP");
        if left_out || *line == "#EXTM3U" || line.starts_with(sequence) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    Some((start, out))
}

/// Decrypts a whole segment; None when the key does not fit it.
pub fn decrypt(key: &[u8], iv: u128, data: &[u8]) -> Option<Vec<u8>> {
    cbc::Decryptor::<aes::Aes128>::new_from_slices(key, &iv.to_be_bytes())
        .ok()?
        .decrypt_padded_vec::<Pkcs7>(data)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encrypted_mp4_playlists_are_taken_over() {
        let mp4 = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"k?a=1,2\",IV=0x0A\n#EXTINF:6,\n0.m4s\n#EXT-X-KEY:METHOD=AES-128,URI=\"k2\"\n#EXTINF:6,\n1.m4s\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:6,\n2.m4s\n";
        let keys = segment_keys(mp4).unwrap();
        assert_eq!(keys.len(), mp4.lines().count());
        assert_eq!(keys[2], None, "the init section comes before the key");
        assert_eq!(keys[5], Some(("k?a=1,2".into(), 10)));
        assert_eq!(keys[8], Some(("k2".into(), 8)), "its number is the IV");
        assert_eq!(keys[11], None);

        let ts = mp4.replace("#EXT-X-MAP:URI=\"i.mp4\"\n", "");
        assert!(segment_keys(&ts).is_none());
        let clear = "#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:6,\n0.m4s\n";
        assert!(segment_keys(clear).is_none());
        let drm = mp4.replace("METHOD=NONE", "METHOD=SAMPLE-AES,URI=\"skd://x\"");
        assert!(segment_keys(&drm).is_none());
    }

    #[test]
    fn the_best_picture_and_its_sound_are_picked() {
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"low\",DEFAULT=NO,URI=\"low.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=900,RESOLUTION=1920x1080,CODECS=\"avc1,mp4a\",AUDIO=\"a\"\nhd.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=990,RESOLUTION=640x360,AUDIO=\"a\"\nsd.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=950,RESOLUTION=1920x1080,AUDIO=\"a\"\n\nhd2.m3u8\n#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=9999,RESOLUTION=3840x2160,URI=\"i.m3u8\"\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"a\",DEFAULT=YES,URI=\"s.m3u8\"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"b\",DEFAULT=YES,URI=\"other.m3u8\"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"mid\",DEFAULT=YES,URI=\"mid.m3u8\"\n";
        let picked = |m: &str| best_streams(m);
        assert_eq!(
            picked(master),
            Some(("hd2.m3u8".into(), Some("mid.m3u8".into())))
        );
        // No default: the first of the group.
        let plain = master.replace("NAME=\"mid\",DEFAULT=YES", "NAME=\"mid\"");
        assert_eq!(picked(&plain).unwrap().1.as_deref(), Some("low.m3u8"));
        // The default sound comes with the picture.
        let muxed = master.replace(",URI=\"mid.m3u8\"", "");
        assert_eq!(picked(&muxed), Some(("hd2.m3u8".into(), None)));
        // Sizes unknown: the richest one. No sound of its own.
        let bare = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=5\na.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=7\nb.m3u8\n";
        assert_eq!(picked(bare), Some(("b.m3u8".into(), None)));
        assert_eq!(picked("#EXTM3U\n#EXTINF:6,\n0.ts\n"), None);
        assert_eq!(picked("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=5\n"), None);
    }

    #[test]
    fn a_live_playlist_loses_its_newest_segments() {
        let head = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n";
        let list =
            |n: usize| -> String { (0..n).map(|i| format!("#EXTINF:4.0,\n{i}.ts\n")).collect() };
        let fast = "#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES\n";
        let part = "#EXT-X-PART:DURATION=1,URI=\"p.ts\"\n";
        let live = format!("{head}{fast}{}{part}", list(6));
        assert_eq!(
            held_back(&live, 6.0),
            Some(format!("{head}{}", list(4))),
            "in whole segments"
        );
        assert_eq!(held_back(&live, 60.0), Some(format!("{head}{}", list(3))));
        assert_eq!(held_back(&format!("{live}#EXT-X-ENDLIST"), 6.0), None);
        assert_eq!(held_back("#EXTM3U\n", 6.0), None);
    }

    #[test]
    fn a_playlist_is_cut_at_the_segment_a_moment_is_in() {
        let list = "#EXTM3U\n#EXTINF:3.5,\na.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:6.0,\nb.ts\n#EXTINF:6.0,x\nc.ts\n";
        assert_eq!(from_segment(list, 4.0), None, "live");
        let list = format!("{list}#EXT-X-ENDLIST\n");
        let start = |at: f64| from_segment(&list, at).map(|(start, _)| start);
        let found = [0.0, 3.4, 3.49, 9.0, 12.0, 99.0].map(start);
        assert_eq!(found, [0.0, 0.0, 3.5, 3.5, 9.5, 9.5].map(Some));
        assert_eq!(from_segment("#EXTM3U\n#EXT-X-ENDLIST", 1.0), None);
    }

    #[test]
    fn what_later_segments_need_stays_in_a_cut_playlist() {
        let list = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:6,\n0.m4s\n#EXTINF:6,\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n1.m4s\n#EXTINF:6,\n2.m4s\n#EXT-X-ENDLIST\n";
        let (start, cut) = from_segment(list, 13.0).unwrap();
        assert_eq!(start, 12.0);
        assert_eq!(cut, "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:9\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:6,\n2.m4s\n#EXT-X-ENDLIST\n");
        // Its number is the IV, also when cut.
        let last = |body: &str| segment_keys(body).unwrap().into_iter().flatten().last();
        assert_eq!(last(&cut), last(list));

        let parts = "#EXTM3U\n#EXTINF:6,\n#EXT-X-BYTERANGE:10@0\nf.ts\n#EXTINF:6,\n#EXT-X-BYTERANGE:10\nf.ts\n#EXT-X-ENDLIST\n";
        assert!(from_segment(parts, 0.0).is_some());
        assert_eq!(from_segment(parts, 7.0), None, "it goes on after the first");
        let placed = parts.replace("RANGE:10\n", "RANGE:10@10\n");
        assert_eq!(from_segment(&placed, 7.0).unwrap().0, 6.0);
    }

    #[test]
    fn a_segment_is_decrypted_with_its_key_only() {
        // openssl enc -aes-128-cbc -K 000102…0f -iv 0…01 of "hello segment"
        let key: Vec<u8> = (0..16).collect();
        let secret = [
            0xbe, 0xb8, 0x00, 0xbc, 0x14, 0xb8, 0x1d, 0x7b, 0x32, 0xc9, 0x7e, 0xa9, 0xa9, 0xa6,
            0xf1, 0x95,
        ];
        assert_eq!(decrypt(&key, 1, &secret).unwrap(), b"hello segment");
        assert!(decrypt(&key[..5], 1, &secret).is_none());
        assert!(decrypt(&key, 1, &secret[..5]).is_none());
    }
}
