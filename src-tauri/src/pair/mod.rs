//! Two computers bringing their data together, with no server and no account.
//!
//! One shows a QR code and waits (`show_pairing_code`); the other reads it
//! from a picture and connects over the network both are on (`join_pairing`).
//! The first asks its user before anything is told. Then each gets what a
//! backup of the other holds, and its page adds that as it would a file's
//! (`backup::restore_backup`). Sign-ins stay where they are: sites take the
//! same session on two computers for a stolen one.

mod code;
mod link;

use crate::backup::{self, BackupInfo};
use code::Code;
use link::Link;
use serde::{Deserialize, Serialize};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, UserAttentionType};

/// How long a code can be used, and its user may think about the question.
const CODE_LIFE: Duration = Duration::from_secs(5 * 60);
const ANSWER_WAIT: Duration = Duration::from_secs(2 * 60);
/// How long the other may take for the next part of its data.
const DATA_WAIT: Duration = Duration::from_secs(30);
const CONNECT_WAIT: Duration = Duration::from_secs(2);
const SMALL: usize = 4096;

/// What the page is told.
#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Another computer wants in: is it the user's, showing the same digits?
    Ask {
        name: String,
        digits: String,
    },
    /// This one is in and waits for the other's user.
    Waiting {
        digits: String,
    },
    /// The user of the other one agreed, or this one's did.
    Exchanging,
    /// The other's data is here, to be added with `restore_backup`.
    Received {
        name: String,
        info: BackupInfo,
    },
    Failed {
        error: String,
    },
}

struct Session {
    stop: Arc<AtomicBool>,
    /// Closed to end whatever waits for it.
    stream: Option<TcpStream>,
    /// What the user answers: whether to agree, and to send API keys too.
    answer: Option<Sender<Option<bool>>>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize, Deserialize)]
struct Hello {
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    agreed: bool,
    name: String,
}

/// A name from another computer, as it may be shown.
fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    match name.trim() {
        "" => "?".into(),
        name => name.into(),
    }
}

fn to_json(value: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|e| e.to_string())
}

fn from_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(link::lost)
}

/// Ends the session there is and starts one, whose end `stop` tells.
fn begin(answer: Option<Sender<Option<bool>>>) -> Arc<AtomicBool> {
    end();
    let stop = Arc::new(AtomicBool::new(false));
    *session() = Some(Session {
        stop: stop.clone(),
        stream: None,
        answer,
    });
    stop
}

fn end() {
    if let Some(s) = session().take() {
        s.stop.store(true, Ordering::Relaxed);
        match (s.answer, s.stream) {
            // Not answered yet: the other computer is told no.
            (Some(answer), _) => {
                let _ = answer.send(None);
            }
            (None, Some(stream)) => {
                let _ = stream.shutdown(Shutdown::Both);
            }
            (None, None) => {}
        }
    }
    backup::forget_received();
}

/// Has `end` close `stream` too. False when the session has ended already.
fn holds(stop: &Arc<AtomicBool>, stream: &TcpStream) -> bool {
    match session().as_mut() {
        Some(s) if Arc::ptr_eq(&s.stop, stop) => {
            s.stream = stream.try_clone().ok();
            true
        }
        _ => false,
    }
}

/// Runs a side of the exchange in its own thread. How it fails is told unless
/// the user ended it, which is why it failed then.
fn run(
    stop: Arc<AtomicBool>,
    on_event: Channel<Event>,
    work: impl FnOnce(&Arc<AtomicBool>, &dyn Fn(Event)) -> Result<(), String> + Send + 'static,
) {
    std::thread::spawn(move || {
        let tell = |e: Event| {
            if !stop.load(Ordering::Relaxed) {
                let _ = on_event.send(e);
            }
        };
        if let Err(error) = work(&stop, &tell) {
            tell(Event::Failed { error });
        }
    });
}

#[derive(Serialize)]
pub struct Shown {
    pub side: usize,
    /// See `code::squares`.
    pub squares: String,
    pub minutes: u64,
}

/// Shows a code and waits for the computer that reads it.
#[tauri::command(async)]
pub fn show_pairing_code(app: AppHandle, on_event: Channel<Event>) -> Result<Shown, String> {
    let addresses = code::own_addresses();
    if addresses.is_empty() {
        return Err(err!("pair.noNetwork"));
    }
    let failed = |e: std::io::Error| e.to_string();
    let listener = TcpListener::bind("0.0.0.0:0").map_err(failed)?;
    listener.set_nonblocking(true).map_err(failed)?;
    let mut key = link::Key::default();
    getrandom::fill(&mut key).map_err(|e| e.to_string())?;
    let code = Code {
        key,
        port: listener.local_addr().map_err(failed)?.port(),
        addresses,
    };
    let (side, squares) = code::squares(&code.text())?;
    let (answer, answers) = channel();
    let stop = begin(Some(answer));
    run(stop, on_event, move |stop, tell| {
        host(&app, listener, &code.key, answers, stop, tell)
    });
    Ok(Shown {
        side,
        squares,
        minutes: CODE_LIFE.as_secs() / 60,
    })
}

/// The first computer that has the key. Others are passed over, and nobody
/// else is let in once there is one.
fn first_with_key(
    listener: TcpListener,
    key: &link::Key,
    stop: &Arc<AtomicBool>,
    until: Instant,
) -> Result<(Link, String), String> {
    while !stop.load(Ordering::Relaxed) {
        if Instant::now() >= until {
            return Err(err!("pair.expired"));
        }
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        // On Windows it is as the listener is.
        if stream.set_nonblocking(false).is_err() || !holds(stop, &stream) {
            continue;
        }
        let met = Link::open(stream, key, true).and_then(|mut link| {
            let hello: Hello = from_json(&link.receive(SMALL)?)?;
            Ok((link, clean(&hello.name)))
        });
        if let Ok(met) = met {
            return Ok(met);
        }
    }
    Err(err!("pair.expired"))
}

fn host(
    app: &AppHandle,
    listener: TcpListener,
    key: &link::Key,
    answers: Receiver<Option<bool>>,
    stop: &Arc<AtomicBool>,
    tell: &dyn Fn(Event),
) -> Result<(), String> {
    let (mut link, name) = first_with_key(listener, key, stop, Instant::now() + CODE_LIFE)?;
    tell(Event::Ask {
        name: name.clone(),
        digits: link.digits.clone(),
    });
    // The user may be looking at the app they sent the picture with.
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(UserAttentionType::Critical));
    }
    let answer = answers.recv_timeout(ANSWER_WAIT).unwrap_or(None);
    link.send(&to_json(&Answer {
        agreed: answer.is_some(),
        name: crate::platform::computer_name(),
    })?)?;
    let Some(keys) = answer else {
        return Err(err!("pair.expired"));
    };
    tell(Event::Exchanging);
    link.wait_up_to(DATA_WAIT)?;
    link.send(&backup::for_other_computer(app, keys)?)?;
    let theirs = link.receive(backup::MAX_BYTES)?;
    let info = backup::keep_received(app, &theirs)?;
    link.send(b"done")?;
    tell(Event::Received { name, info });
    Ok(())
}

/// The code in a picture the user chose; see `code::read_picture`.
#[tauri::command(async)]
pub fn read_pairing_code(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let text = match request.body() {
        tauri::ipc::InvokeBody::Raw(picture) => code::read_picture(picture)?,
        // The other way the page can be answered, when the first is blocked.
        tauri::ipc::InvokeBody::Json(list) => {
            code::read_picture(&Vec::<u8>::deserialize(list).map_err(|e| e.to_string())?)?
        }
    };
    Code::parse(&text).map(|_| text)
}

/// Connects to the computer whose code was read. `keys`: sends the API keys
/// here too.
#[tauri::command(async)]
pub fn join_pairing(
    app: AppHandle,
    code: String,
    keys: bool,
    on_event: Channel<Event>,
) -> Result<(), String> {
    let code = Code::parse(&code)?;
    let stop = begin(None);
    run(stop, on_event, move |stop, tell| {
        join(&app, &code, keys, stop, tell)
    });
    Ok(())
}

fn connect(code: &Code, stop: &Arc<AtomicBool>) -> Result<Link, String> {
    for place in code.places() {
        let Ok(stream) = TcpStream::connect_timeout(&place.into(), CONNECT_WAIT) else {
            continue;
        };
        if !holds(stop, &stream) {
            break;
        }
        // Another computer may have that address on this one's network.
        if let Ok(link) = Link::open(stream, &code.key, false) {
            return Ok(link);
        }
    }
    Err(err!("pair.unreachable"))
}

fn join(
    app: &AppHandle,
    code: &Code,
    keys: bool,
    stop: &Arc<AtomicBool>,
    tell: &dyn Fn(Event),
) -> Result<(), String> {
    let mut link = connect(code, stop)?;
    link.send(&to_json(&Hello {
        name: crate::platform::computer_name(),
    })?)?;
    tell(Event::Waiting {
        digits: link.digits.clone(),
    });
    link.wait_up_to(ANSWER_WAIT + DATA_WAIT)?;
    let answer: Answer = from_json(&link.receive(SMALL)?)?;
    if !answer.agreed {
        return Err(err!("pair.declined"));
    }
    tell(Event::Exchanging);
    link.wait_up_to(DATA_WAIT)?;
    let theirs = link.receive(backup::MAX_BYTES)?;
    let info = backup::keep_received(app, &theirs)?;
    link.send(&backup::for_other_computer(app, keys)?)?;
    link.receive(SMALL)?;
    tell(Event::Received {
        name: clean(&answer.name),
        info,
    });
    Ok(())
}

/// Agrees to the computer that asks, and whether it gets the API keys here.
#[tauri::command]
pub fn accept_pairing(keys: bool) {
    if let Some(answer) = session().as_mut().and_then(|s| s.answer.take()) {
        let _ = answer.send(Some(keys));
    }
}

/// Ends it, at any point: the code is of no use any more, and what was
/// received but not added is forgotten.
#[tauri::command(async)]
pub fn stop_pairing() {
    end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_computer_with_the_key_gets_in_and_only_one() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let at = listener.local_addr().unwrap();
        let stop = begin(None);
        let others = std::thread::spawn(move || {
            assert!(Link::open(TcpStream::connect(at).unwrap(), &[1; 32], false).is_err());
            let mut link = Link::open(TcpStream::connect(at).unwrap(), &[9; 32], false).unwrap();
            let hello = Hello {
                name: "Lap\u{7}top".into(),
            };
            link.send(&to_json(&hello).unwrap()).unwrap();
            link.digits
        });
        let until = Instant::now() + Duration::from_secs(20);
        let (link, name) = first_with_key(listener, &[9; 32], &stop, until).unwrap();
        assert_eq!(name, "Laptop");
        assert_eq!(others.join().unwrap(), link.digits);
        assert!(TcpStream::connect_timeout(&at, Duration::from_millis(500)).is_err());

        // Its end closes the connection, and the next one is not its.
        end();
        assert!(stop.load(Ordering::Relaxed));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let another = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert!(!holds(&stop, &another));
    }

    #[test]
    fn names_are_fit_to_show() {
        assert_eq!(clean(" \n "), "?");
        assert_eq!(clean(&"a".repeat(99)).len(), 60);
    }
}
