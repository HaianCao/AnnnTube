//! The code one computer shows and the other reads from a picture: where the
//! first one is, and the key that lets the other in, once.
//!
//! `ANNNTUBE1:<key in hex>:<port>:<address>/<address>`, in the characters a QR
//! code holds most of.

use super::link::Key;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, UdpSocket};

const MARK: &str = "ANNNTUBE";
const VERSION: &str = "1";
const MAX_ADDRESSES: usize = 6;
/// The widest picture looked at; the page makes larger ones smaller.
const MAX_SIDE: usize = 4096;

#[derive(Debug, PartialEq)]
pub struct Code {
    pub key: Key,
    pub port: u16,
    pub addresses: Vec<Ipv4Addr>,
}

/// Whether an address is one of a home or office network, or of a private one
/// over the internet (100.64.0.0/10): a code must not lead anywhere else.
fn is_near(ip: &Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
}

/// This computer's own, the one it reaches others from first.
pub fn own_addresses() -> Vec<Ipv4Addr> {
    // Nothing is sent: the system only picks the way it would take.
    let main = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and_then(|()| s.local_addr()))
        .ok()
        .map(|a| a.ip());
    let mut found: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(if_addrs::Interface::is_oper_up)
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if is_near(&ip) => Some(ip),
            _ => None,
        })
        .collect();
    found.sort_by_key(|ip| (Some(IpAddr::V4(*ip)) != main, ip.is_link_local()));
    found.dedup();
    found.truncate(MAX_ADDRESSES);
    found
}

impl Code {
    pub fn text(&self) -> String {
        let key: String = self.key.iter().map(|b| format!("{b:02X}")).collect();
        let at: Vec<String> = self.addresses.iter().map(ToString::to_string).collect();
        format!("{MARK}{VERSION}:{key}:{}:{}", self.port, at.join("/"))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let not_one = || err!("pair.noCode");
        let rest = text.trim().strip_prefix(MARK).ok_or_else(not_one)?;
        let (version, rest) = rest.split_once(':').ok_or_else(not_one)?;
        if version != VERSION {
            return Err(err!("pair.otherVersion"));
        }
        let parts: Vec<&str> = rest.split(':').collect();
        let [hex, port, at] = parts[..] else {
            return Err(not_one());
        };
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(not_one());
        }
        let mut key = Key::default();
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| not_one())?;
        }
        let addresses: Vec<Ipv4Addr> = at
            .split('/')
            .take(MAX_ADDRESSES)
            .filter_map(|a| a.parse().ok())
            .filter(is_near)
            .collect();
        let port = port.parse().map_err(|_| not_one())?;
        if addresses.is_empty() || port == 0 {
            return Err(not_one());
        }
        Ok(Self {
            key,
            port,
            addresses,
        })
    }

    pub fn places(&self) -> impl Iterator<Item = SocketAddrV4> + '_ {
        self.addresses
            .iter()
            .map(|a| SocketAddrV4::new(*a, self.port))
    }
}

/// The squares of the QR code of `text`: how many a side, and each row after
/// the other, '1' for a dark one.
pub fn squares(text: &str) -> Result<(usize, String), String> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium)
        .map_err(|e| e.to_string())?;
    let side = qr.size();
    let dark = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .map(|(x, y)| if qr.get_module(x, y) { '1' } else { '0' })
        .collect();
    Ok((side as usize, dark))
}

/// Finds this app's code in a picture: its width, four bytes with the least
/// first, then how light each point is.
pub fn read_picture(bytes: &[u8]) -> Result<String, String> {
    let none = || err!("pair.noCode");
    let (head, light) = bytes.split_first_chunk::<4>().ok_or_else(none)?;
    let width = u32::from_le_bytes(*head) as usize;
    if width == 0 || width > MAX_SIDE || light.len() % width != 0 {
        return Err(none());
    }
    let height = light.len() / width;
    if height == 0 || height > MAX_SIDE {
        return Err(none());
    }
    let at = |x: usize, y: usize| light[y * width + x];
    // The middle of a point and those around it: evens out the specks of a
    // photo or of a picture a chat app made smaller.
    let smooth = |x: usize, y: usize| {
        let (mut sum, mut n) = (0u32, 0);
        for y in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            for x in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                sum += u32::from(at(x, y));
                n += 1;
            }
        }
        (sum / n) as u8
    };
    // Twice as large, for a code of few points.
    let large = |x: usize, y: usize| {
        let near = |v: usize, most: usize| (v / 2, (v / 2 + v % 2).min(most - 1));
        let ((x0, x1), (y0, y1)) = (near(x, width), near(y, height));
        let sum = [at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)].map(u32::from);
        (sum.iter().sum::<u32>() / 4) as u8
    };
    // As plain black and white: a small code on a large dark screen is lost
    // when what is dark is told from its surroundings.
    let plain = |light: u8| if light < 128 { 0 } else { 255 };
    find_code(width, height, at)
        .or_else(|| find_code(width, height, |x, y| plain(at(x, y))))
        .or_else(|| find_code(width, height, smooth))
        .or_else(|| {
            let small = width.max(height) <= MAX_SIDE / 2;
            small.then(|| {
                find_code(width * 2, height * 2, large)
                    .or_else(|| find_code(width * 2, height * 2, |x, y| plain(large(x, y))))
            })?
        })
        .ok_or_else(none)
}

fn find_code(width: usize, height: usize, light: impl Fn(usize, usize) -> u8) -> Option<String> {
    rqrr::PreparedImage::prepare_from_greyscale(width, height, light)
        .detect_grids()
        .iter()
        .filter_map(|g| g.decode().ok())
        .map(|(_, text)| text)
        .find(|text| text.starts_with(MARK))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code() -> Code {
        Code {
            key: std::array::from_fn(|i| i as u8 * 7),
            port: 50123,
            addresses: vec![Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(10, 0, 0, 3)],
        }
    }

    #[test]
    fn a_code_is_read_from_its_picture() {
        let text = code().text();
        let (side, dark) = squares(&text).unwrap();
        // Six points a square and four empty squares around.
        let width = (side + 8) * 6;
        let mut picture = (width as u32).to_le_bytes().to_vec();
        for y in 0..width {
            for x in 0..width {
                let (x, y) = ((x / 6).wrapping_sub(4), (y / 6).wrapping_sub(4));
                let is_dark = x < side && y < side && dark.as_bytes()[y * side + x] == b'1';
                picture.push(if is_dark { 20 } else { 240 });
            }
        }
        let read = read_picture(&picture).unwrap();
        assert_eq!(Code::parse(&read).unwrap(), code());
        assert!(read_picture(&picture[..999]).is_err());
        assert!(read_picture(&[0; 5]).is_err());
        assert!(read_picture(&[]).is_err());
    }

    #[test]
    fn a_small_code_is_found_on_a_large_dark_screen() {
        let text = code().text();
        let (side, dark) = squares(&text).unwrap();
        let (width, height) = (1920usize, 1080);
        let mut picture = (width as u32).to_le_bytes().to_vec();
        picture.resize(4 + width * height, 12);
        for y in 0..(side + 8) * 3 {
            for x in 0..(side + 8) * 3 {
                let (a, b) = ((x / 3).wrapping_sub(4), (y / 3).wrapping_sub(4));
                let is_dark = a < side && b < side && dark.as_bytes()[b * side + a] == b'1';
                picture[4 + (y + 401) * width + x + 803] = if is_dark { 0 } else { 255 };
            }
        }
        assert_eq!(read_picture(&picture).unwrap(), text);
    }

    #[test]
    fn a_code_leads_only_to_computers_nearby() {
        let with = |at: &str| {
            let text = code().text();
            let (start, _) = text.rsplit_once(':').unwrap();
            Code::parse(&format!("{start}:{at}")).map(|c| c.addresses.len())
        };
        assert_eq!(with("192.168.1.2/8.8.8.8/127.0.0.1/100.100.1.1"), Ok(2));
        assert!(with("8.8.8.8").is_err());
        assert!(with("evil.test").is_err());
        assert!(with("").is_err());
    }

    #[test]
    fn other_codes_are_refused() {
        let why = |t: &str| crate::errors::code_of(&Code::parse(t).unwrap_err()).unwrap();
        assert_eq!(why("https://example.com"), "pair.noCode");
        assert_eq!(why("ANNNTUBE1:12:1:10.0.0.1"), "pair.noCode");
        assert_eq!(why("ANNNTUBE2:anything"), "pair.otherVersion");
        let not_ascii = format!("ANNNTUBE1:{}:1:10.0.0.1", "é".repeat(32));
        assert_eq!(why(&not_ascii), "pair.noCode");
    }
}
