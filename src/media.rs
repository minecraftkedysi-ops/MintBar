//! Çalan müzik ya da video: Linux MPRIS2 (D-Bus) oturumlarını izler ve yönetir.
use crate::image::{self, Pixels};
use crate::sys;
use std::process::Command;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub art: Option<Pixels>,
}

#[derive(Clone, Default, PartialEq)]
pub struct Source {
    pub bus: String,
    pub title: String,
    pub app: String,
    pub playing: bool,
    pub shown: bool,
}

pub static NOW: Mutex<Option<Track>> = Mutex::new(None);
pub static SOURCES: Mutex<Vec<Source>> = Mutex::new(Vec::new());

pub enum Ask {
    Pick(usize),
    Toggle,
    Next,
    Previous,
}

pub fn start(message: u32) -> Sender<Ask> {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let mut chosen_bus: Option<String> = None;
        let mut last_sig = String::new();
        let mut last_art_url = String::new();
        let mut cached_art: Option<Pixels> = None;

        loop {
            while let Ok(ask) = rx.try_recv() {
                match ask {
                    Ask::Pick(idx) => {
                        let list = SOURCES.lock().unwrap().clone();
                        if let Some(s) = list.get(idx) {
                            chosen_bus = Some(s.bus.clone());
                        }
                    }
                    Ask::Toggle | Ask::Next | Ask::Previous => {
                        if let Some(bus) = chosen_bus.clone().or_else(|| SOURCES.lock().unwrap().iter().find(|s| s.shown).map(|s| s.bus.clone())) {
                            let method = match ask {
                                Ask::Toggle => "PlayPause",
                                Ask::Next => "Next",
                                _ => "Previous",
                            };
                            let _ = Command::new("gdbus")
                                .args([
                                    "call", "--session",
                                    "--dest", &bus,
                                    "--object-path", "/org/mpris/MediaPlayer2",
                                    "--method", &format!("org.mpris.MediaPlayer2.Player.{method}"),
                                ])
                                .output();
                        }
                    }
                }
            }

            let players = list_players();
            let mut entries = vec![];
            for bus in &players {
                let status = player_prop(bus, "PlaybackStatus").unwrap_or_default();
                let playing = status.contains("Playing");
                let meta = player_prop(bus, "Metadata").unwrap_or_default();
                let title = meta_field(&meta, "xesam:title").unwrap_or_default();
                let artist = meta_field(&meta, "xesam:artist").unwrap_or_default();
                let art_url = meta_field(&meta, "mpris:artUrl").unwrap_or_default();
                let app = bus
                    .strip_prefix("org.mpris.MediaPlayer2.")
                    .unwrap_or(bus)
                    .split('.')
                    .next()
                    .unwrap_or("Medya")
                    .to_string();
                if !title.is_empty() || playing {
                    entries.push((bus.clone(), app, title, artist, art_url, playing));
                }
            }

            let active_idx = chosen_bus
                .as_ref()
                .and_then(|b| entries.iter().position(|e| &e.0 == b))
                .or_else(|| entries.iter().position(|e| e.5))
                .or_else(|| (!entries.is_empty()).then_some(0));

            let sig = if let Some(i) = active_idx {
                let e = &entries[i];
                chosen_bus = Some(e.0.clone());
                format!("{}|{}|{}|{}|{}|{}", e.0, e.2, e.3, e.4, e.5, entries.len())
            } else {
                chosen_bus = None;
                String::new()
            };

            if sig != last_sig {
                last_sig = sig;
                let sources: Vec<Source> = entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| Source {
                        bus: e.0.clone(),
                        app: e.1.clone(),
                        title: e.2.clone(),
                        playing: e.5,
                        shown: Some(i) == active_idx,
                    })
                    .collect();
                *SOURCES.lock().unwrap() = sources;

                *NOW.lock().unwrap() = active_idx.map(|i| {
                    let e = &entries[i];
                    if e.4 != last_art_url {
                        last_art_url = e.4.clone();
                        cached_art = load_art(&last_art_url);
                    }
                    Track {
                        title: e.2.clone(),
                        artist: e.3.clone(),
                        app: e.1.clone(),
                        playing: e.5,
                        art: cached_art.clone(),
                    }
                });
                sys::notify(message, 0);
            }

            let _ = rx.recv_timeout(Duration::from_millis(1200));
        }
    });
    tx
}

fn list_players() -> Vec<String> {
    let Ok(out) = Command::new("gdbus")
        .args([
            "call", "--session",
            "--dest", "org.freedesktop.DBus",
            "--object-path", "/org/freedesktop/DBus",
            "--method", "org.freedesktop.DBus.ListNames",
        ])
        .output()
    else {
        return vec![];
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.split('\'')
        .filter(|s| s.starts_with("org.mpris.MediaPlayer2."))
        .map(str::to_string)
        .collect()
}

fn player_prop(bus: &str, prop: &str) -> Option<String> {
    let out = Command::new("gdbus")
        .args([
            "call", "--session",
            "--dest", bus,
            "--object-path", "/org/mpris/MediaPlayer2",
            "--method", "org.freedesktop.DBus.Properties.Get",
            "org.mpris.MediaPlayer2.Player", prop,
        ])
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn meta_field(meta: &str, key: &str) -> Option<String> {
    let needle = format!("'{key}':");
    let rest = meta.split_once(&needle)?.1.trim_start();
    // GVariant: <'Değer'> veya <['Sanatçı']>
    let after_quote = rest.split_once('\'')?.1;
    let mut out = String::new();
    let mut chars = after_quote.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else if c == '\'' {
            break;
        } else {
            out.push(c);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn load_art(url: &str) -> Option<Pixels> {
    if let Some(path) = url.strip_prefix("file://") {
        let decoded = decode_url(path);
        return image::from_file(&decoded, 96);
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let out = Command::new("curl")
            .args(["-fsSL", "--max-time", "4", url])
            .output()
            .ok()?;
        if out.status.success() && out.stdout.len() < 5_000_000 {
            return image::from_bytes(&out.stdout, 96);
        }
    }
    None
}

fn decode_url(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
