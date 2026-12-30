//! İndirilenler paneli: son indirilen dosyalar, küçük resimler, rafa atma, çöp kutusu ve klasörü açma.
use crate::find::size_text;
use crate::gfx::*;
use crate::image::Pixels;
use crate::motion::Spring;
use crate::shell;
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

const WIDTH: f32 = 420.0;
const HEAD: f32 = 44.0;
const ROW: f32 = 52.0;
const VIEW: f32 = 7.0 * ROW;
const FOOT: f32 = 46.0;

struct Entry {
    path: String,
    name: String,
    folder: bool,
    size: u64,
    mtime: u64,
}

static THUMBS: Mutex<Vec<(String, Option<Pixels>)>> = Mutex::new(Vec::new());

#[derive(PartialEq, Clone, Copy)]
enum Hit {
    Row(usize),
    Keep(usize),
    Trash(usize),
    OpenDir,
    Phone,
}

pub struct Files {
    items: Vec<Entry>,
    thumbs: HashMap<String, Option<Bitmap>>,
    asked: HashSet<String>,
    hover: Option<Hit>,
    scroll: Spring,
    glow: Spring,
    jobs: Sender<String>,
}

impl Files {
    pub fn new(message: u32) -> Files {
        let (jobs, rx) = channel::<String>();
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            while let Ok(path) = rx.recv() {
                let pic = shell::thumbnail(&path, 48);
                THUMBS.lock().unwrap().push((path, pic));
                sys::notify(message, 0);
            }
        });
        Files {
            items: vec![],
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            hover: None,
            scroll: Spring::new(0.0, 380.0, 0.0),
            glow: Spring::new(0.0, 500.0, 0.0),
            jobs,
        }
    }

    pub fn refresh(&mut self) {
        let dir = shell::downloads_dir();
        let mut out = vec![];
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                out.push(Entry {
                    path: e.path().to_string_lossy().into_owned(),
                    name,
                    folder: m.is_dir(),
                    size: m.len(),
                    mtime,
                });
            }
        }
        out.sort_by(|a, b| b.mtime.cmp(&a.mtime));
        out.truncate(80);
        self.items = out;
        self.scroll.to = self.scroll.to.min(self.limit());
    }

    pub fn receive(&mut self, g: &Gfx) -> bool {
        let list = std::mem::take(&mut *THUMBS.lock().unwrap());
        if list.is_empty() {
            return false;
        }
        for (path, pic) in list {
            self.thumbs.insert(path, pic.and_then(|(b, w, h)| g.bitmap(&b, w, h)));
        }
        true
    }

    fn limit(&self) -> f32 {
        (self.items.len() as f32 * ROW - VIEW).max(0.0)
    }

    fn at(&self, x: f32, y: f32) -> Option<Hit> {
        let (_, h) = self.size();
        if y >= h - FOOT {
            let fy = h - FOOT + 7.0;
            if rect(12.0, fy, 150.0, 32.0).contains(x, y) {
                return Some(Hit::OpenDir);
            }
            if rect(WIDTH - 162.0, fy, 150.0, 32.0).contains(x, y) {
                return Some(Hit::Phone);
            }
            return None;
        }
        if y < HEAD || y >= HEAD + VIEW {
            return None;
        }
        let i = ((y - HEAD + self.scroll.x) / ROW) as usize;
        if i >= self.items.len() {
            return None;
        }
        if x > WIDTH - 44.0 {
            Some(Hit::Trash(i))
        } else if x > WIDTH - 78.0 {
            Some(Hit::Keep(i))
        } else {
            Some(Hit::Row(i))
        }
    }
}

impl View for Files {
    fn size(&self) -> (f32, f32) {
        (WIDTH, HEAD + VIEW + FOOT)
    }

    fn moved(&mut self, x: f32, y: f32) -> bool {
        let now = self.at(x, y);
        if now == self.hover {
            return false;
        }
        self.hover = now;
        self.glow.jump(0.0);
        self.glow.to = 1.0;
        true
    }

    fn left(&mut self) -> bool {
        self.hover.take().is_some()
    }

    fn step(&mut self, dt: f32) -> bool {
        self.scroll.step(dt);
        self.glow.step(dt);
        self.scroll.moving() | self.glow.moving()
    }

    fn click(&mut self, x: f32, y: f32) -> Option<Act> {
        match self.at(x, y)? {
            Hit::OpenDir => Some(Act::Explorer(shell::downloads_dir().to_string_lossy().into_owned())),
            Hit::Phone => Some(Act::Phone),
            Hit::Row(i) => {
                let p = self.items[i].path.clone();
                if crate::model::is_model(&p) {
                    Some(Act::Preview3D(p))
                } else {
                    Some(Act::OpenFile(p))
                }
            }
            Hit::Keep(i) => Some(Act::Keep(self.items[i].path.clone())),
            Hit::Trash(i) => Some(Act::Trash(self.items[i].path.clone())),
        }
    }

    fn wheel(&mut self, notches: f32) -> bool {
        self.scroll.to = (self.scroll.to - notches * ROW * 2.0).clamp(0.0, self.limit());
        true
    }

    fn paint(&mut self, g: &Gfx) {
        let p = pal();
        let (w, h) = self.size();
        g.panel(rect(0.0, 0.0, w, h), 20.0);
        g.text("İndirilenler", &g.value, rect(18.0, 0.0, 200.0, HEAD), p.text);
        g.text(&format!("{} öğe", self.items.len()), &g.note, rect(w - 110.0, 0.0, 92.0, HEAD), p.faint);
        g.line((14.0, HEAD - 1.0), (w - 14.0, HEAD - 1.0), 1.0, p.text.alpha(0.08));

        let mut need = vec![];
        let scroll = self.scroll.x;
        let hover = self.hover;
        let glow = self.glow.x;
        g.clip(rect(6.0, HEAD, w - 12.0, VIEW), || {
            if self.items.is_empty() {
                g.text("İndirilenler klasörü boş.", &g.middle, rect(16.0, HEAD + 20.0, w - 32.0, 40.0), p.faint);
            }
            for (i, item) in self.items.iter().enumerate() {
                let y = HEAD + i as f32 * ROW - scroll;
                if y + ROW < HEAD || y > HEAD + VIEW {
                    continue;
                }
                let on = matches!(hover, Some(Hit::Row(n) | Hit::Keep(n) | Hit::Trash(n)) if n == i);
                if on {
                    hover_fill(g, rect(10.0, y + 2.0, w - 20.0, ROW - 4.0), 11.0, glow);
                }
                let ir = rect(18.0, y + 10.0, 32.0, 32.0);
                if let Some(opt) = self.thumbs.get(&item.path) {
                    if let Some(b) = opt {
                        g.image_round(b, ir, 6.0);
                    } else {
                        g.text(if item.folder { "\u{E8B7}" } else { "\u{EA90}" }, &g.icons, ir, p.accent);
                    }
                } else {
                    g.text(if item.folder { "\u{E8B7}" } else { "\u{EA90}" }, &g.icons, ir, p.faint);
                    if self.asked.insert(item.path.clone()) {
                        need.push(item.path.clone());
                    }
                }
                g.text(&item.name, &g.body, rect(58.0, y + 6.0, w - 148.0, 20.0), p.text);
                let sub = if item.folder { "Klasör".into() } else { size_text(item.size) };
                g.text(&sub, &g.tiny, rect(58.0, y + 26.0, w - 148.0, 16.0), p.faint);
                if on {
                    let kr = rect(w - 76.0, y + 11.0, 28.0, 28.0);
                    hover_fill(g, kr, 8.0, (hover == Some(Hit::Keep(i))) as i32 as f32 * 1.4);
                    g.text("\u{E7B8}", &g.icons, kr, p.accent);
                    let tr = rect(w - 44.0, y + 11.0, 28.0, 28.0);
                    hover_fill(g, tr, 8.0, (hover == Some(Hit::Trash(i))) as i32 as f32 * 1.4);
                    g.text("\u{E74D}", &g.icons, tr, p.bad);
                }
            }
        });
        for path in need {
            let _ = self.jobs.send(path);
        }

        g.line((14.0, h - FOOT), (w - 14.0, h - FOOT), 1.0, p.text.alpha(0.08));
        let fy = h - FOOT + 7.0;
        let b1 = rect(12.0, fy, 150.0, 32.0);
        hover_fill(g, b1, 9.0, if hover == Some(Hit::OpenDir) { glow } else { 0.0 });
        g.text("\u{E8B7}", &g.icons, rect(b1.left + 4.0, b1.top, 24.0, 32.0), p.faint);
        g.text("Klasörü aç", &g.label, rect(b1.left + 30.0, b1.top, 110.0, 32.0), p.text);

        let b2 = rect(w - 162.0, fy, 150.0, 32.0);
        hover_fill(g, b2, 9.0, if hover == Some(Hit::Phone) { glow } else { 0.0 });
        g.text("\u{E8EA}", &g.icons, rect(b2.left + 4.0, b2.top, 24.0, 32.0), p.accent);
        g.text("Telefondan al", &g.label, rect(b2.left + 30.0, b2.top, 112.0, 32.0), p.text);
    }
}
