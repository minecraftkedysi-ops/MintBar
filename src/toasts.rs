//! Bildirim merkezi ve durum kartları (Linux Mint için hafif ve güvenli bildirim listesi).
use crate::image::Pixels;
use crate::sys;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

#[derive(Clone, Default)]
pub struct Note {
    pub id: u32,
    pub aumid: String,
    pub app: String,
    pub title: String,
    pub body: String,
    pub time: String,
    pub buttons: Vec<String>,
    pub icon: Option<Pixels>,
}

static LIST: Mutex<Vec<Note>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

pub fn all() -> Vec<Note> {
    LIST.lock().unwrap().clone()
}

pub fn push(app: &str, title: &str, body: &str) -> Note {
    let t = sys::local_time();
    let note = Note {
        id: NEXT_ID.fetch_add(1, Relaxed),
        aumid: app.to_lowercase(),
        app: app.into(),
        title: title.into(),
        body: body.into(),
        time: format!("{:02}:{:02}", t.hour, t.minute),
        buttons: vec![],
        icon: None,
    };
    let mut l = LIST.lock().unwrap();
    l.insert(0, note.clone());
    l.truncate(40);
    note
}

pub fn drop_note(id: u32) {
    LIST.lock().unwrap().retain(|n| n.id != id);
}

pub fn clear() {
    LIST.lock().unwrap().clear();
}
