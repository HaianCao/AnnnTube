//! Talking to the caption service of an extension. Its script says where to
//! connect and what the messages mean; the app keeps the connection:
//!
//! ```js
//! function captions({ lang }) {
//!   return {
//!     url: "wss://…",            // on the extension's `domains` or `hosts`
//!     start: ["…"],              // text messages sent first
//!     audio: '{"audio":"{audio}"}', // one per 0.1 s; {audio} is 16 kHz mono PCM as base64
//!     end: "…",                  // once there is no more sound (optional)
//!     lang: "vi",                // the language the text comes in
//!     // All optional, what this service is like:
//!     voiceRate: 24000,          // samples per second of its voice
//!     speed: 2,                  // how much faster than speech it takes sound
//!     lag: { text: 2.3, source: 1.6, voice: 2.4 }, // seconds of sound after
//!                                // which its words and voice come
//!     joining: ["and"],          // words a long line is best cut before
//!   };
//! }
//! function captionsRead(message) {
//!   // Any of: ready (sound may be sent), source (words as spoken),
//!   // text (words translated), voice (a list of 16-bit mono PCM as base64),
//!   // closing (the service ends soon), error.
//!   return { ready: true };
//! }
//! ```

use crate::plugins::js::{is_public_ip, JsScript};
use serde::Deserialize;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket};

const SCRIPT_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a look for new messages may take.
const POLL: Duration = Duration::from_millis(10);
const MAX_MESSAGE: usize = 8 * 1024 * 1024;

/// How long after they were said words and voice come, in seconds of sound.
/// Where exactly a sentence starts is then found in the sound (see `speech`).
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Lag {
    pub text: f64,
    pub source: f64,
    pub voice: f64,
}

impl Default for Lag {
    fn default() -> Self {
        Self {
            text: 2.0,
            source: 2.0,
            voice: 2.0,
        }
    }
}

const fn as_spoken() -> f64 {
    1.0
}

#[derive(Deserialize, Debug, Clone)]
pub struct Plan {
    pub url: String,
    #[serde(default)]
    pub start: Vec<String>,
    pub audio: String,
    #[serde(default)]
    pub end: Option<String>,
    pub lang: String,
    #[serde(default, rename = "voiceRate")]
    pub voice_rate: Option<u32>,
    #[serde(default = "as_spoken")]
    pub speed: f64,
    #[serde(default)]
    pub lag: Lag,
    #[serde(default)]
    pub joining: Vec<String>,
}

#[derive(Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Said {
    pub voice: Vec<String>,
    pub ready: bool,
    pub source: Option<String>,
    pub text: Option<String>,
    pub closing: bool,
    pub error: Option<String>,
}

pub enum Heard {
    Said(Said),
    Nothing,
    /// Closed by the service, with its reason if it gave one.
    Closed(Option<String>),
}

/// What the script plans for captions in `lang`. No request is made.
pub fn plan(script: &JsScript, lang: &str) -> Result<Plan, String> {
    let out = script.call(
        "captions",
        serde_json::json!([{ "lang": lang }]),
        SCRIPT_TIMEOUT,
    )?;
    let plan: Plan = serde_json::from_value(out)
        .map_err(|e| format!("captions() returned invalid data: {e}"))?;
    if !plan.audio.contains("{audio}") {
        return Err("captions(): audio needs {audio}".into());
    }
    if plan
        .voice_rate
        .is_some_and(|r| !(8000..=48000).contains(&r))
    {
        return Err("captions(): voiceRate must be 8000 to 48000".into());
    }
    if !(1.0..=4.0).contains(&plan.speed) {
        return Err("captions(): speed must be 1 to 4".into());
    }
    let Lag {
        text,
        source,
        voice,
    } = plan.lag;
    if ![text, source, voice]
        .iter()
        .all(|l| (0.0..=10.0).contains(l))
    {
        return Err("captions(): lag must be 0 to 10 seconds".into());
    }
    if plan.joining.len() > 200 {
        return Err("captions(): joining may have 200 words".into());
    }
    if plan.lang.is_empty() || plan.lang.len() > 16 {
        return Err("captions(): lang must be a language code".into());
    }
    Ok(plan)
}

/// The addresses `url` may be reached at, after the rules every request of an
/// extension follows. Only `wss`, but for a service on the user's own network.
fn addresses(script: &JsScript, url: &reqwest::Url) -> Result<Vec<std::net::SocketAddr>, String> {
    let host = url.host_str().unwrap_or_default();
    let plain = url.scheme() == "ws" && script.local_network;
    if url.scheme() != "wss" && !plain {
        return Err("captions(): url must start with wss://".into());
    }
    let allowed = script.allowed_hosts.as_deref().unwrap_or_default();
    if !crate::plugins::headers::host_allowed(host, allowed) {
        return Err(format!("The plugin may not reach '{host}'"));
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let found: Vec<_> = (bare, port)
        .to_socket_addrs()
        .map_err(|_| err!("captions.offline"))?
        .filter(|a| script.local_network || is_public_ip(a.ip()))
        .collect();
    if found.is_empty() {
        return Err(err!("captions.offline"));
    }
    Ok(found)
}

pub struct Service<'a> {
    script: &'a JsScript,
    plan: &'a Plan,
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
}

impl<'a> Service<'a> {
    /// Errors never carry the address, which may hold the user's key.
    pub fn connect(script: &'a JsScript, plan: &'a Plan) -> Result<Self, String> {
        let url = reqwest::Url::parse(&plan.url).map_err(|_| "captions(): url is not valid")?;
        let stream = addresses(script, &url)?
            .iter()
            .find_map(|a| TcpStream::connect_timeout(a, CONNECT_TIMEOUT).ok())
            .ok_or_else(|| err!("captions.offline"))?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));
        let request = url
            .as_str()
            .into_client_request()
            .map_err(|_| "captions(): url is not valid")?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) = tungstenite::client_tls_with_config(request, stream, Some(config), None)
            .map_err(|e| match e {
                tungstenite::HandshakeError::Failure(Error::Http(r)) => {
                    err!("captions.refused", detail = r.status())
                }
                _ => err!("captions.offline"),
            })?;
        let mut service = Self {
            script,
            plan,
            socket,
        };
        for message in &plan.start {
            service.send(message.clone())?;
        }
        let tcp = match service.socket.get_ref() {
            MaybeTlsStream::Plain(s) => s,
            MaybeTlsStream::Rustls(s) => &s.sock,
            _ => return Err(err!("captions.offline")),
        };
        tcp.set_read_timeout(Some(POLL))
            .map_err(|e| e.to_string())?;
        Ok(service)
    }

    fn send(&mut self, text: String) -> Result<(), String> {
        self.socket
            .send(Message::text(text))
            .map_err(|_| err!("captions.offline"))
    }

    pub fn send_sound(&mut self, pcm: &[u8]) -> Result<(), String> {
        let audio = crate::plugins::jsutil::base64_encode(pcm);
        self.send(self.plan.audio.replace("{audio}", &audio))
    }

    pub fn send_end(&mut self) -> Result<(), String> {
        match &self.plan.end {
            Some(end) => self.send(end.clone()),
            None => Ok(()),
        }
    }

    /// The next message, waiting only a moment for one.
    pub fn hear(&mut self) -> Result<Heard, String> {
        let text = match self.socket.read() {
            Ok(Message::Text(t)) => t.to_string(),
            // Some services send their JSON as bytes.
            Ok(Message::Binary(b)) => String::from_utf8_lossy(&b).into_owned(),
            Ok(Message::Close(frame)) => {
                let reason = frame
                    .map(|f| f.reason.to_string())
                    .filter(|r| !r.trim().is_empty())
                    .map(|r| self.without_secrets(&r));
                return Ok(Heard::Closed(reason));
            }
            Ok(_) => return Ok(Heard::Nothing),
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(Heard::Nothing);
            }
            Err(_) => return Ok(Heard::Closed(None)),
        };
        let out = self
            .script
            .call("captionsRead", serde_json::json!([text]), SCRIPT_TIMEOUT)?;
        let said: Option<Said> = serde_json::from_value(out)
            .map_err(|e| format!("captionsRead() returned invalid data: {e}"))?;
        let mut said = said.unwrap_or_default();
        said.error = said.error.map(|e| self.without_secrets(&e));
        Ok(Heard::Said(said))
    }

    /// What a service says about a key may repeat the key.
    fn without_secrets(&self, text: &str) -> String {
        let mut out = text.to_string();
        for secret in self.script.secrets() {
            out = out.replace(&secret, "***");
        }
        out.chars().take(300).collect()
    }

    pub fn close(mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}
