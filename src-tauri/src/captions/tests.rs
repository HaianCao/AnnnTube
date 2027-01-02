use super::session::{Captions, Control, Event, Session};
use super::sound::{Next, Source, CHUNK_BYTES};
use super::*;
use crate::plugins::js::JsScript;
use crate::plugins::registry::PluginManifest;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tungstenite::Message;

/// A service that answers a word for each second of sound, or refuses.
fn service(refuse: Option<&'static str>, break_after: Option<u32>) -> (String, Arc<AtomicU32>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/live?key=topsecret", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicU32::new(0));
    let count = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let call = count.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                let mut ws = tungstenite::accept(stream).unwrap();
                let _hello = ws.read();
                if let Some(reason) = refuse {
                    let _ = ws.close(Some(tungstenite::protocol::CloseFrame {
                        code: 1007.into(),
                        reason: reason.into(),
                    }));
                    while ws.read().is_ok() {}
                    return;
                }
                let _ = ws.send(Message::binary(r#"{"ok":1}"#.as_bytes().to_vec()));
                let mut chunks = 0;
                while let Ok(m) = ws.read() {
                    let Message::Text(t) = m else { continue };
                    if t.contains("pcm") {
                        chunks += 1;
                        if chunks % 10 == 0 {
                            let n = chunks / 10;
                            let _ = ws.send(Message::text(format!(
                                r#"{{"w":"Đây là câu thứ {n} đó. "}}"#
                            )));
                        }
                        if call == 0 && break_after == Some(chunks) {
                            return;
                        }
                    }
                }
            });
        }
    });
    (url, calls)
}

fn script(url: &str, hosts: &str) -> JsScript {
    let m: PluginManifest = serde_json::from_value(serde_json::json!({
        "id": "cc", "name": "CC", "version": "0.1.0", "author": "t", "description": "d",
        "kind": "captions", "domains": [], "hosts": [hosts], "search_prefix": null,
        "main_url": "http://127.0.0.1:1/main.js", "permissions": ["network", "local_network"],
    }))
    .unwrap();
    crate::plugins::registry::validate_manifest(&m).unwrap();
    let source = format!(
        "function captions({{ lang }}) {{ return {{ url: '{url}', start: ['hello'],
           audio: '{{\"pcm\":\"{{audio}}\"}}', end: 'bye', lang, voiceRate: 24000,
           speed: 2, lag: {{ text: 2.3, source: 1.6, voice: 2.4 }} }}; }}
         function captionsRead(raw) {{ const m = JSON.parse(raw);
           return {{ ready: !!m.ok, text: m.w, source: m.w && 'w ', voice: m.w && ['AAAA'] }}; }}"
    );
    JsScript::from_manifest(&m, source, std::env::temp_dir())
}

#[test]
fn a_plan_says_what_its_service_is_like() {
    let plan = |more: &str| {
        let mut s = script("ws://127.0.0.1:1/", "127.0.0.1");
        s.source = format!(
            "function captions() {{ return {{ url: 'wss://a.b', audio: '{{audio}}', lang: 'vi', {more} }}; }}"
        )
        .into();
        service::plan(&s, "vi")
    };
    let plain = plan("").unwrap();
    assert_eq!((plain.speed, plain.lag.text), (1.0, 2.0));
    let own = plan("speed: 2, lag: { text: 3 }, joining: ['et']").unwrap();
    assert_eq!((own.speed, own.lag.text, own.lag.voice), (2.0, 3.0, 2.0));
    assert_eq!(own.joining, ["et"]);
    for wrong in ["speed: 50", "speed: 0", "lag: { voice: -1 }", "lang: ''"] {
        assert!(plan(wrong).is_err(), "{wrong}");
    }
}

/// Silence of a given length.
struct Silence(u32);

impl Source for Silence {
    fn next(&mut self, _: Duration) -> Next {
        if self.0 == 0 {
            return Next::End { ok: true };
        }
        self.0 -= 1;
        Next::Chunk(vec![0; CHUNK_BYTES])
    }
}

/// Runs a session over a video of `length` seconds until `until` says so.
fn run(
    script: &JsScript,
    made: Captions,
    at: f64,
    length: f64,
    until: impl Fn(&Event, &Control) -> bool,
) -> (Vec<Event>, Captions) {
    let plan = service::plan(script, "vi").unwrap();
    let control = Control::new(at);
    control.tell(at, length);
    let events = Mutex::new(Vec::new());
    let saved = Mutex::new(made.clone());
    Session {
        script,
        plan: &plan,
        control: &control,
        open_sound: &|from| {
            Ok(Box::new(Silence(((length - from) * 10.0).round() as u32)) as Box<dyn Source>)
        },
        tell: &|e| {
            if until(&e, &control) {
                control.stop();
            }
            events.lock().unwrap().push(e);
        },
        save: &|made| *saved.lock().unwrap() = made.clone(),
        made,
        voice: false,
        voiced: Default::default(),
        live: None,
        heard: false,
    }
    .run();
    (events.into_inner().unwrap(), saved.into_inner().unwrap())
}

fn done(e: &Event, _: &Control) -> bool {
    matches!(e, Event::Working { from: None, .. } | Event::Failed { .. })
}

#[test]
fn a_short_video_gets_its_captions_and_keeps_them() {
    let (url, calls) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let (events, made) = run(&script, Captions::default(), 0.0, 5.0, done);
    assert!(events.iter().any(|e| matches!(e, Event::Lines { .. })));
    assert!(made.text.len() >= 5, "{:?}", made.text);
    assert_eq!(made.text[0].text, "Đây là câu thứ 1 đó.");
    assert!(made.text.iter().all(|c| c.start <= 5.0 && c.end > c.start));
    assert!(!made.source.is_empty());
    assert_eq!(made.parts.gap_from(0.0), 5.0);

    // Again: nothing is left to do, so the service is not asked.
    let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
    save(&conn, "v", "cc", "vi", &made).unwrap();
    let kept = load(&conn, "v", "cc", "vi");
    assert_eq!(kept, made);
    assert_eq!(load(&conn, "v", "cc", "en"), Captions::default());
    let (events, _) = run(&script, kept, 0.0, 5.0, |_, _| true);
    assert_eq!(events.len(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn with_the_history_cleared_only_captions_of_known_videos_are_kept() {
    let conn = crate::db::init_db_at(std::path::Path::new(":memory:")).unwrap();
    conn.execute(
        "INSERT INTO media_meta(uri,source_id,title,updated_at)
         VALUES('https://t.test/half','tube','Half-watched',1)",
        [],
    )
    .unwrap();
    assert!(still_known(&conn, "https://t.test/half"));
    assert!(!still_known(&conn, "https://t.test/watched"));
    assert!(still_known(&conn, "D:\\v\\a.mp4"));
}

#[test]
fn only_what_is_missing_is_made() {
    let (url, _) = service(None, None);
    let mut made = Captions::default();
    made.parts.add(3.0, 60.0);
    made.text.push(super::cues::Cue {
        start: 4.0,
        end: 5.0,
        text: "cũ".into(),
        open: false,
    });
    let (_, made) = run(&script(&url, "127.0.0.1"), made, 0.0, 60.0, done);
    assert_eq!(made.parts.gap_from(0.0), 60.0);
    assert!(made.text.iter().any(|c| c.text == "cũ"));
    assert!(made.text.iter().filter(|c| c.start < 3.0).count() >= 2);
}

#[test]
fn a_broken_connection_is_taken_up_where_it_broke() {
    let (url, calls) = service(None, Some(45));
    let all = |_: &Event, _: &Control| false;
    let script = script(&url, "127.0.0.1");
    let (_, made) = run(&script, Captions::default(), 0.0, 6.0, move |e, c| {
        // The second time it ends well.
        static ENDS: AtomicU32 = AtomicU32::new(0);
        all(e, c)
            || (matches!(e, Event::Working { from: None, .. })
                && ENDS.fetch_add(1, Ordering::SeqCst) == 1)
    });
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(made.parts.gap_from(0.0), 6.0);
    let starts: Vec<f64> = made.text.iter().map(|c| c.start).collect();
    assert!(starts.windows(2).all(|w| w[0] < w[1]), "{starts:?}");
}

#[test]
fn a_refusal_is_told_once_and_never_shows_the_address() {
    let (url, calls) = service(Some("API key not valid"), None);
    let (events, made) = run(
        &script(&url, "127.0.0.1"),
        Captions::default(),
        0.0,
        5.0,
        |_, _| false,
    );
    let Some(Event::Failed { error }) = events.last() else {
        panic!("{events:?}");
    };
    assert!(error.contains("captions.refused") && error.contains("API key not valid"));
    assert!(!error.contains("topsecret"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(made, Captions::default());
}

#[test]
fn a_script_reaches_only_its_hosts() {
    let (url, calls) = service(None, None);
    let script = script(&url, "api.example.com");
    let plan = service::plan(&script, "vi").unwrap();
    let error = service::Service::connect(&script, &plan).err().unwrap();
    assert!(error.contains("may not reach"), "{error}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn what_comes_after_a_kept_part_is_made_while_the_user_is_still_in_it() {
    let (url, calls) = service(None, None);
    let mut made = Captions::default();
    made.parts.add(0.0, 20.0);
    let (_, made) = run(&script(&url, "127.0.0.1"), made, 3.0, 25.0, done);
    assert_eq!(made.parts.gap_from(0.0), 25.0);
    assert!(made.text.iter().any(|c| c.start > 20.0));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_video_of_unknown_length_ends_with_its_sound() {
    let (url, calls) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let plan = service::plan(&script, "vi").unwrap();
    let control = Control::new(0.0);
    let opened = AtomicU32::new(0);
    std::thread::scope(|s| {
        s.spawn(|| {
            Session {
                script: &script,
                plan: &plan,
                control: &control,
                open_sound: &|from| {
                    opened.fetch_add(1, Ordering::SeqCst);
                    Ok(Box::new(Silence(((1.0 - from) * 10.0).round() as u32)) as Box<dyn Source>)
                },
                tell: &|_| {},
                save: &|_| {},
                made: Captions::default(),
                voice: false,
                voiced: Default::default(),
                live: None,
                heard: false,
            }
            .run()
        });
        std::thread::sleep(Duration::from_millis(6500));
        control.stop();
    });
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// The site does not answer.
struct Unreachable;

impl Source for Unreachable {
    fn next(&mut self, _: Duration) -> Next {
        Next::End { ok: false }
    }
}

/// Runs over a video of 20 seconds whose sound, opened for the n-th time,
/// goes no further than `ends(n)` (below 0: does not open), until `secs`
/// have passed.
fn run_cut(ends: impl Fn(u32) -> f64 + Sync, secs: f64) -> (Captions, Vec<Event>, u32) {
    let (url, _) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let plan = service::plan(&script, "vi").unwrap();
    let control = Control::new(0.0);
    control.tell(0.0, 20.0);
    let opened = AtomicU32::new(0);
    let saved = Mutex::new(Captions::default());
    let events = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        s.spawn(|| {
            Session {
                script: &script,
                plan: &plan,
                control: &control,
                open_sound: &|from| {
                    let end = ends(opened.fetch_add(1, Ordering::SeqCst));
                    if end < 0.0 {
                        return Ok(Box::new(Unreachable) as Box<dyn Source>);
                    }
                    let chunks = ((end - from) * 10.0).round().max(0.0) as u32;
                    Ok(Box::new(Silence(chunks)) as Box<dyn Source>)
                },
                tell: &|e| events.lock().unwrap().push(e),
                save: &|made| *saved.lock().unwrap() = made.clone(),
                made: Captions::default(),
                voice: false,
                voiced: Default::default(),
                live: None,
                heard: false,
            }
            .run()
        });
        let until = std::time::Instant::now() + Duration::from_secs_f64(secs);
        while std::time::Instant::now() < until && saved.lock().unwrap().parts.gap_from(0.0) < 20.0
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        control.stop();
    });
    (
        saved.into_inner().unwrap(),
        events.into_inner().unwrap(),
        opened.load(Ordering::SeqCst),
    )
}

#[test]
fn sound_cut_off_half_way_is_taken_up_again() {
    let (made, _, opened) = run_cut(|n| if n == 0 { 8.0 } else { 20.0 }, 40.0);
    assert_eq!(opened, 2);
    assert_eq!(made.parts.gap_from(0.0), 20.0);
    assert!(made.text.iter().any(|c| c.start < 7.0));
    assert!(made.text.iter().any(|c| c.start > 12.0));
}

#[test]
fn a_network_gone_for_a_moment_does_not_end_the_captions() {
    let (made, events, opened) = run_cut(
        |n| match n {
            0 => 8.0,
            1 | 2 => -1.0,
            _ => 20.0,
        },
        40.0,
    );
    assert_eq!(opened, 4);
    assert_eq!(made.parts.gap_from(0.0), 20.0);
    assert!(!events.iter().any(|e| matches!(e, Event::Failed { .. })));
    // A video that never gave any sound is not waited for.
    let (_, events, opened) = run_cut(|_| -1.0, 5.0);
    assert_eq!(opened, 1);
    assert!(matches!(events.last(), Some(Event::Failed { .. })));
}

#[test]
fn sound_shorter_than_its_video_is_not_asked_for_without_end() {
    let (made, events, opened) = run_cut(|_| 3.0, 28.0);
    // Tried again a few times, then left at that, with no complaint.
    assert_eq!(opened, 4);
    assert!(!events.iter().any(|e| matches!(e, Event::Failed { .. })));
    // The rest is not kept as done: it may come another day.
    assert_eq!(made.parts.gap_from(0.0), 3.0);
}

#[test]
fn what_an_older_version_took_for_done_is_listened_to_again() {
    let kept = |version: u32| {
        let cue = r#"{"start":1.0,"end":42.5,"text":"Hết"}"#;
        format!(r#"{{"version":{version},"parts":[[0.0,3600.0]],"text":[{cue}],"source":[]}}"#)
    };
    let made = Captions::read(&kept(3)).unwrap();
    assert_eq!(made.parts.gap_from(0.0), 42.5);
    assert_eq!(made.text.len(), 1);
    assert_eq!(
        Captions::read(&kept(4)).unwrap().parts.gap_from(0.0),
        3600.0
    );
    assert!(Captions::read(&kept(2)).is_none());
}

#[test]
fn a_voice_is_made_even_where_the_lines_are_kept() {
    let (url, _) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let plan = service::plan(&script, "vi").unwrap();
    let mut made = Captions::default();
    made.parts.add(0.0, 40.0);
    let old = |start: f64| super::cues::Cue {
        start,
        end: start + 1.0,
        text: "cũ".into(),
        open: false,
    };
    made.text = vec![old(1.0), old(7.0), old(30.0)];
    let control = Control::new(0.0);
    control.tell(0.0, 12.0);
    let voices = Mutex::new(Vec::new());
    let saved = Mutex::new(Captions::default());
    Session {
        script: &script,
        plan: &plan,
        control: &control,
        open_sound: &|from| {
            Ok(Box::new(Silence(((12.0 - from) * 10.0).round() as u32)) as Box<dyn Source>)
        },
        tell: &|e| {
            if done(&e, &control) {
                control.stop();
            }
            if let Event::Voice { at, rate, .. } = e {
                voices.lock().unwrap().push((at, rate));
            }
        },
        save: &|made| *saved.lock().unwrap() = made.clone(),
        made,
        voice: true,
        voiced: Default::default(),
        live: None,
        heard: false,
    }
    .run();
    let voices = voices.into_inner().unwrap();
    assert!(voices.len() >= 4, "{voices:?}");
    assert!(voices.iter().all(|(at, rate)| *at >= 2.0 && *rate == 24000));
    // The lines came anew where the voice was made, and only there.
    let saved = saved.into_inner().unwrap();
    let old: Vec<f64> = saved
        .text
        .iter()
        .filter(|c| c.text == "cũ")
        .map(|c| c.start)
        .collect();
    assert_eq!(old, [1.0, 30.0]);
    assert!(saved.text.len() > 3);
}

#[test]
fn a_live_stream_that_cannot_be_opened_is_captioned_as_it_is_heard() {
    let (url, calls) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let plan = service::plan(&script, "vi").unwrap();
    let control = Control::new(100.0);
    let lines = Mutex::new(Vec::new());
    let (sender, sound) = sync_channel(100);
    std::thread::scope(|s| {
        let (script, plan, control, lines) = (&script, &plan, &control, &lines);
        s.spawn(move || {
            Session {
                script,
                plan,
                control,
                open_sound: &|_| Err("a live stream is not opened again".into()),
                tell: &|e| {
                    if let Event::Lines { text, .. } = e {
                        lines.lock().unwrap().extend(text.last().cloned());
                    }
                },
                save: &|_| panic!("nothing to keep"),
                made: Captions::default(),
                voice: false,
                voiced: Default::default(),
                live: None,
                heard: false,
            }
            .run_live(sound, &|| Err("no second stream".into()))
        });
        for i in 0..40 {
            let at = 100.0 + f64::from(i) * 0.1;
            let pcm = vec![0; CHUNK_BYTES];
            sender.send(LiveSound { at, pcm }).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(500));
        control.stop();
    });
    let lines = lines.into_inner().unwrap();
    assert!(lines.len() >= 3, "{lines:?}");
    // Each is there to be read when it comes.
    assert!(lines
        .iter()
        .all(|c| c.start >= 100.9 && c.end > c.start + 3.0));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn lines_kept_by_an_older_version_are_made_again() {
    let made = Captions::default();
    let json = serde_json::to_string(&made).unwrap();
    assert_eq!(Captions::read(&json), Some(made));
    assert_eq!(
        Captions::read(r#"{"parts":[],"text":[],"source":[]}"#),
        None
    );
}

/// A live stream as the site has it: some seconds at once, then as they come.
struct OnAir {
    pcm: Vec<u8>,
    sent: usize,
    since: std::time::Instant,
}

impl Source for OnAir {
    fn next(&mut self, wait: Duration) -> Next {
        let there = 80 + (self.since.elapsed().as_secs_f64() * 10.0) as usize;
        if self.sent >= there {
            std::thread::sleep(wait.min(Duration::from_millis(20)));
            return Next::Wait;
        }
        self.sent += 1;
        let start = (self.sent - 1) * CHUNK_BYTES;
        Next::Chunk(self.pcm[start..start + CHUNK_BYTES].to_vec())
    }
}

#[test]
fn a_live_player_is_found_and_held_back_so_that_lines_come_in_time() {
    let (url, _) = service(None, None);
    let script = script(&url, "127.0.0.1");
    let plan = service::plan(&script, "vi").unwrap();
    let control = Control::new(1000.0);
    let pcm = super::live::tests::babble(60);
    let since = std::time::Instant::now();
    let held = Mutex::new(0.0);
    let lines = Mutex::new(Vec::new());
    let (sender, sound) = sync_channel(1000);
    std::thread::scope(|s| {
        let (script, plan, control, pcm) = (&script, &plan, &control, &pcm);
        let (held, lines) = (&held, &lines);
        s.spawn(move || {
            Session {
                script,
                plan,
                control,
                open_sound: &|_| Err("only the feed".into()),
                tell: &|e| match e {
                    Event::Hold { secs } => *held.lock().unwrap() += secs,
                    Event::Lines { text, .. } => {
                        let early = text.last().map(|c| c.start - control.at());
                        lines.lock().unwrap().extend(early);
                    }
                    Event::Failed { error } => panic!("{error}"),
                    _ => {}
                },
                save: &|_| {},
                made: Captions::default(),
                voice: false,
                voiced: Default::default(),
                live: None,
                heard: false,
            }
            .run_live(sound, &|| {
                Ok(Box::new(OnAir {
                    pcm: pcm.clone(),
                    sent: 0,
                    since,
                }))
            })
        });
        // It plays 7 s into the feed, which is 1 s behind the newest sound.
        let mut played = 0u32;
        while since.elapsed() < Duration::from_secs(20) {
            let due = since.elapsed().as_secs_f64() - *held.lock().unwrap();
            if f64::from(played) * 0.1 < due {
                let at = 1000.0 + f64::from(played) * 0.1;
                let start = (70 + played as usize) * CHUNK_BYTES;
                let pcm = pcm[start..start + CHUNK_BYTES].to_vec();
                sender.send(LiveSound { at, pcm }).unwrap();
                control.tell(at, 0.0);
                played += 1;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        control.stop();
    });
    let held = held.into_inner().unwrap();
    assert!((4.5..7.0).contains(&held), "{held}");
    // Once held back, lines are there before what they translate is heard.
    let lines = lines.into_inner().unwrap();
    assert!(lines.len() >= 4, "{lines:?}");
    assert!(lines.iter().rev().take(2).all(|e| *e > 0.0), "{lines:?}");
}
