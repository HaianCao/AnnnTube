//! The encrypted connection of two computers. Both hold the one-time key of
//! the code one of them showed, which no other can take part without; each
//! connection has keys of its own (Noise NNpsk0), so one that was recorded
//! stays unreadable to whoever finds the picture of the code later.

use snow::{Builder, HandshakeState, TransportState};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_SHA256";
/// Names this protocol, so that another one's messages are not taken for its.
const PROLOGUE: &[u8] = b"AnnnTube pair 1";
/// The most a message of Noise holds, and what of it is not ours.
const FRAME: usize = 65535;
const TAG: usize = 16;
const HANDSHAKE_WAIT: Duration = Duration::from_secs(5);

pub type Key = [u8; 32];

pub struct Link {
    stream: TcpStream,
    noise: TransportState,
    /// Six digits both computers show: another one in between, or another
    /// than the user means, has others.
    pub digits: String,
}

pub fn lost(e: impl std::fmt::Display) -> String {
    eprintln!("[pair] {e}");
    err!("pair.lost")
}

fn write_frame(stream: &mut TcpStream, frame: &[u8]) -> Result<(), String> {
    let length = u16::try_from(frame.len()).map_err(lost)?;
    stream
        .write_all(&[&length.to_be_bytes()[..], frame].concat())
        .map_err(lost)
}

fn read_frame(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    let mut length = [0; 2];
    stream.read_exact(&mut length).map_err(lost)?;
    let mut frame = vec![0; u16::from_be_bytes(length).into()];
    stream.read_exact(&mut frame).map_err(lost)?;
    Ok(frame)
}

fn say(noise: &mut HandshakeState, stream: &mut TcpStream) -> Result<(), String> {
    let mut frame = [0; 256];
    let n = noise.write_message(&[], &mut frame).map_err(lost)?;
    write_frame(stream, &frame[..n])
}

fn hear(noise: &mut HandshakeState, stream: &mut TcpStream) -> Result<(), String> {
    let frame = read_frame(stream)?;
    let mut nothing = vec![0; frame.len()];
    noise.read_message(&frame, &mut nothing).map_err(lost)?;
    Ok(())
}

impl Link {
    /// Agrees on keys with the other computer. `shows`: this one shows the code.
    pub fn open(mut stream: TcpStream, key: &Key, shows: bool) -> Result<Self, String> {
        stream.set_nodelay(true).map_err(lost)?;
        stream
            .set_read_timeout(Some(HANDSHAKE_WAIT))
            .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(30))))
            .map_err(lost)?;
        let builder = Builder::new(PATTERN.parse().map_err(lost)?)
            .prologue(PROLOGUE)
            .and_then(|b| b.psk(0, key))
            .map_err(lost)?;
        let mut noise = if shows {
            builder.build_responder()
        } else {
            builder.build_initiator()
        }
        .map_err(lost)?;
        if shows {
            hear(&mut noise, &mut stream)?;
            say(&mut noise, &mut stream)?;
        } else {
            say(&mut noise, &mut stream)?;
            hear(&mut noise, &mut stream)?;
        }
        let hash = noise.get_handshake_hash();
        let number = hash[..8].iter().fold(0u64, |n, b| (n << 8) | u64::from(*b)) % 1_000_000;
        Ok(Self {
            stream,
            digits: format!("{:03} {:03}", number / 1000, number % 1000),
            noise: noise.into_transport_mode().map_err(lost)?,
        })
    }

    /// How long to wait for the other from now on.
    pub fn wait_up_to(&self, time: Duration) -> Result<(), String> {
        self.stream.set_read_timeout(Some(time)).map_err(lost)
    }

    fn send_frame(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut frame = vec![0; bytes.len() + TAG];
        let n = self.noise.write_message(bytes, &mut frame).map_err(lost)?;
        write_frame(&mut self.stream, &frame[..n])
    }

    fn receive_frame(&mut self) -> Result<Vec<u8>, String> {
        let frame = read_frame(&mut self.stream)?;
        let mut bytes = vec![0; frame.len()];
        let n = self.noise.read_message(&frame, &mut bytes).map_err(lost)?;
        bytes.truncate(n);
        Ok(bytes)
    }

    pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
        self.send_frame(&(message.len() as u64).to_be_bytes())?;
        for part in message.chunks(FRAME - TAG) {
            self.send_frame(part)?;
        }
        Ok(())
    }

    /// The next message, refused when longer than `limit`.
    pub fn receive(&mut self, limit: usize) -> Result<Vec<u8>, String> {
        let head: [u8; 8] = self
            .receive_frame()?
            .try_into()
            .map_err(|_| lost("length"))?;
        let length = usize::try_from(u64::from_be_bytes(head)).map_err(lost)?;
        if length > limit {
            return Err(lost("too long"));
        }
        let mut message = Vec::new();
        while message.len() < length {
            let part = self.receive_frame()?;
            if part.is_empty() || message.len() + part.len() > length {
                return Err(lost("length"));
            }
            message.extend(part);
        }
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Two ends that try to open a link with these keys.
    fn open(shown: Key, read: Key) -> (Result<Link, String>, Result<Link, String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let other =
            std::thread::spawn(move || Link::open(TcpStream::connect(at).unwrap(), &read, false));
        let shows = Link::open(listener.accept().unwrap().0, &shown, true);
        (shows, other.join().unwrap())
    }

    #[test]
    fn messages_of_any_length_arrive_and_both_show_the_same_digits() {
        let (shows, reads) = open([7; 32], [7; 32]);
        let (mut a, mut b) = (shows.unwrap(), reads.unwrap());
        assert_eq!(a.digits, b.digits);
        assert_eq!(a.digits.len(), 7);
        let long: Vec<u8> = (0..300_000u32).map(|n| n as u8).collect();
        let sent = long.clone();
        let sender = std::thread::spawn(move || {
            a.send(&sent).unwrap();
            a.send(b"").unwrap();
            a.send(b"end").unwrap();
            a
        });
        assert_eq!(b.receive(300_000).unwrap(), long);
        assert_eq!(b.receive(9).unwrap(), b"");
        assert_eq!(b.receive(9).unwrap(), b"end");
        let mut a = sender.join().unwrap();
        b.send(b"longer than wanted").unwrap();
        assert!(a.receive(4).is_err());
    }

    #[test]
    fn a_computer_without_the_key_gets_nowhere() {
        let (shows, reads) = open([7; 32], [8; 32]);
        assert!(shows.is_err() && reads.is_err());
    }

    #[test]
    fn every_connection_has_digits_of_its_own() {
        let digits = || open([7; 32], [7; 32]).0.unwrap().digits;
        assert_ne!(digits(), digits());
    }
}
