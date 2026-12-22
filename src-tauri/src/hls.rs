//! Decrypts encrypted HLS segments for the player.
//!
//! WebView2 plays AES-128 playlists whose segments are MPEG-TS, but fails on
//! fragmented MP4 ones (`#EXT-X-MAP`), which it plays only in the clear. For
//! those the proxy (server.rs) leaves the key out of the playlist and names
//! it in each segment's address, then hands the segment out decrypted. This
//! is plain HLS encryption, whose key any player is given; DRM is not touched.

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
