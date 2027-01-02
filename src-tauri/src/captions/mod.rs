//! Captions made while a video plays, from its sound, by a service an
//! extension connects to. The app takes the sound of what it plays anyway,
//! sends it a little ahead of the picture, puts the words into lines and
//! keeps them, so a stretch is made once.

mod cues;
mod live;
mod live_session;
mod service;
mod session;
mod sound;
mod speech;
mod stretch;
mod voice;

use crate::db::DbState;
use session::{Captions, Control, Event, Session};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

/// Videos whose captions are kept; the ones used longest ago go first.
const KEPT: i64 = 500;
/// Pieces of live sound waiting to be sent; the player sends four a second.
const LIVE_WAITING: usize = 100;
/// The largest such piece: two seconds.
const MAX_LIVE_SOUND: usize = 64_000;

/// Some sound of a live stream, and where the player was.
pub struct LiveSound {
    pub at: f64,
    pub pcm: Vec<u8>,
}

struct Running {
    id: u32,
    control: Arc<Control>,
    /// Takes the sound of a live stream.
    sound: Option<SyncSender<LiveSound>>,
}

/// One video plays at a time, so one session runs at a time.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn load(conn: &rusqlite::Connection, uri: &str, service: &str, lang: &str) -> Captions {
    conn.query_row(
        "SELECT made FROM captions WHERE uri=?1 AND service=?2 AND lang=?3",
        [uri, service, lang],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|made| Captions::read(&made))
    .unwrap_or_default()
}

fn save(
    conn: &rusqlite::Connection,
    uri: &str,
    service: &str,
    lang: &str,
    made: &Captions,
) -> Result<(), String> {
    if made.parts.is_empty() {
        return Ok(());
    }
    let json = serde_json::to_string(made).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO captions(uri, service, lang, made, updated_at) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(uri, service, lang) DO UPDATE SET made=?4, updated_at=?5",
        rusqlite::params![uri, service, lang, json, crate::utils::now_ms()],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM captions WHERE rowid NOT IN
         (SELECT rowid FROM captions ORDER BY updated_at DESC LIMIT ?1)",
        [KEPT],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Called with the history just cleared and the database still held: captions
/// being made of an online video are kept only while the app still knows it.
pub fn history_cleared() {
    if let Ok(running) = RUNNING.lock() {
        if let Some(r) = running.as_ref() {
            r.control.history_cleared();
        }
    }
}

/// Whether captions of `uri` may be kept after the history was cleared.
fn still_known(conn: &rusqlite::Connection, uri: &str) -> bool {
    !crate::utils::is_web_link(uri)
        || conn
            .query_row("SELECT 1 FROM media_meta WHERE uri=?1", [uri], |_| Ok(()))
            .is_ok()
}

/// What to make captions of.
#[derive(serde::Deserialize)]
pub struct Wanted {
    /// The extension that makes them.
    service: String,
    /// What plays: an address of the app's own server.
    input: String,
    /// The video, however its stream is reached.
    uri: String,
    /// Where it is now, in seconds.
    at: f64,
    /// The language of the app, for a service set to follow it.
    lang: String,
    /// The player then also hands over what it plays, with `captions_sound`.
    live: bool,
    /// Whether to send the voice of the translation too.
    voice: bool,
}

/// Starts making captions while a video plays. Whatever ran before stops.
/// `on_event` gets what was made before first, then each new line.
#[tauri::command(async)]
pub fn start_captions(
    app: AppHandle,
    db: State<'_, DbState>,
    wanted: Wanted,
    on_event: Channel<Event>,
) -> Result<u32, String> {
    let Wanted {
        service,
        input,
        uri,
        at,
        lang,
        live,
        voice,
    } = wanted;
    if !crate::server::is_own_url(&input) {
        return Err(err!("captions.noSound"));
    }
    let script = crate::plugins::caption_script(&app, &db, &service)?;
    let plan = service::plan(&script, &lang)?;
    if voice && plan.voice_rate.is_none() {
        return Err(err!("captions.noVoice"));
    }
    let made = if live {
        Captions::default()
    } else {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        load(&conn, &uri, &service, &plan.lang)
    };
    let (sender, sound) = sync_channel(LIVE_WAITING);
    let control = Arc::new(Control::new(if at.is_finite() { at.max(0.0) } else { 0.0 }));
    let id = {
        let mut running = RUNNING.lock().map_err(|e| e.to_string())?;
        let id = running.as_ref().map_or(1, |r| {
            r.control.stop();
            r.id.wrapping_add(1)
        });
        *running = Some(Running {
            id,
            control: control.clone(),
            sound: live.then_some(sender),
        });
        id
    };
    std::thread::spawn(move || {
        let session = Session {
            script: &script,
            plan: &plan,
            control: &control,
            open_sound: &|from| {
                sound::Sound::open(&input, from).map(|s| Box::new(s) as Box<dyn sound::Source>)
            },
            tell: &|event| {
                let _ = on_event.send(event);
            },
            save: &|made| {
                // There is no way back to a live stream.
                if live {
                    return;
                }
                if let Ok(conn) = app.state::<DbState>().0.lock() {
                    if control.history_is_cleared() && !still_known(&conn, &uri) {
                        return;
                    }
                    if let Err(e) = save(&conn, &uri, &service, &plan.lang, made) {
                        eprintln!("[captions] could not keep them: {e}");
                    }
                }
            },
            made,
            voice,
            voiced: Default::default(),
            live: None,
            heard: false,
        };
        if live {
            session.run_live(sound, &|| {
                sound::Sound::open_live(&input).map(|s| Box::new(s) as Box<dyn sound::Source>)
            });
        } else {
            session.run();
        }
    });
    Ok(id)
}

fn with_running(id: u32, f: impl FnOnce(&Running)) {
    if let Ok(running) = RUNNING.lock() {
        if let Some(r) = running.as_ref().filter(|r| r.id == id) {
            f(r);
        }
    }
}

/// Where the player is now; told twice a second while captions are on.
#[tauri::command]
pub fn captions_at(id: u32, at: f64, length: Option<f64>) {
    with_running(id, |r| r.control.tell(at, length.unwrap_or(0.0)));
}

#[tauri::command]
pub fn stop_captions(id: u32) {
    with_running(id, |r| r.control.stop());
}

/// What the player plays of a live stream, heard from `at` on: 16 kHz mono
/// 16-bit PCM as base64.
#[tauri::command]
pub fn captions_sound(id: u32, at: f64, pcm: String) -> Result<(), String> {
    let pcm = crate::plugins::jsutil::base64_decode(&pcm)?;
    if pcm.len() > MAX_LIVE_SOUND || !at.is_finite() {
        return Err("Invalid sound".into());
    }
    with_running(id, |r| {
        if let Some(sound) = &r.sound {
            // Full while the service is slow: what is said now matters more.
            let _ = sound.try_send(LiveSound { at, pcm });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests;
