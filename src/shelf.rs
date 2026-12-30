//! Dosya rafı: bekletilen dosyaların yolu tutulur; dönüştürme, telefona gönderme ve hızlı açma.
use crate::convert;
use crate::gfx::*;
use crate::image::Pixels;
use crate::motion::Spring;
use crate::shell::{self, read_setting, write_setting};
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

const PAD: f32 = 12.0;
const COLUMNS: usize = 4;
const CELL: (f32, f32) = (96.0, 102.0);
const TOP: f32 = 44.0;
const FOOT: f32 = 48.0;
const EMPTY: f32 = 96.0;
const ROWS: f32 = 3.0;

static PICTURES: Mutex<Vec<(String, Option<Pixels>)>> = Mutex::new(Vec::new());

struct Item {
    path: String,
    name: String,
    picture: Option<Bitmap>,
    gone: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum Over {
    Item(usize),
    Drop(usize),
    Clear,
    Convert,
    Phone,
    Send,
}

pub struct Shelf {
    items: Vec<Item>,
    hover: Option<Over>,
    glow: Spring,
    scroll: Spring,
    jobs: Sender<String>,
    pub work: Option<convert::Work>,
}

impl Shelf {
    pub fn new(message: u32) -> Shelf {
        let (jobs, inbox) = channel::<String>();
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            while let Ok(path) = inbox.recv() {
                let pic = shell::thumbnail(&path, 64);
                PICTURES.lock().unwrap().push((path, pic));
                sys::notify(message, 0);
            }
        });
        let mut shelf = Shelf {
            items: vec![],
            hover: None,
            glow: Spring::new(0.0, 500.0, 0.0),
            scroll: Spring::new(0.0, 340.0, 0.0),
            jobs,
            work: None,
        };
        let saved = read_setting("Raf").unwrap_or_default();
        shelf.put(saved.lines().map(str::to_string).collect());
        shelf
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn paths(&self) -> Vec<String> {
        self.items.iter().filter(|i| !i.gone).map(|i| i.path.clone()).collect()
    }

    pub fn put(&mut self, paths: Vec<String>) {
        for p in paths {
            let p = p.trim().to_string();
            if p.is_empty() || !Path::new(&p).exists() || self.items.iter().any(|i| i.path == p) {
                continue;
            }
            let name = Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            self.items.push(Item { path: p.clone(), name, picture: None, gone: false });
            let _ = self.jobs.send(p);
        }
        self.save();
    }

    pub fn drop_at(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            self.save();
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    pub fn receive(&mut self, g: &Gfx) -> bool {
        let pics = std::mem::take(&mut *PICTURES.lock().unwrap());
        if pics.is_empty() {
            return false;
        }
        for (path, pic) in pics {
            if let Some(it) = self.items.iter_mut().find(|i| i.path == path) {
                it.picture = pic.and_then(|(b, w, h)| g.bitmap(&b, w, h));
            }
        }
        true
    }

    fn save(&self) {
        let text: Vec<&str> = self.items.iter().map(|i| i.path.as_str()).collect();
        write_setting("Raf", &text.join("\n"));
    }

    fn view_h(&self) -> f32 {
        if self.items.is_empty() {
            EMPTY
        } else {
            let rows = (self.items.len().div_ceil(COLUMNS) as f32).min(ROWS);
            rows * CELL.1
        }
    }

    fn limit(&self) -> f32 {
        (self.items.len().div_ceil(COLUMNS) as f32 * CELL.1 - self.view_h()).max(0.0)
    }

    fn at(&self, x: f32, y: f32) -> Option<Over> {
        let (w, h) = self.size();
        if y < TOP {
            return (x > w - 88.0 && !self.items.is_empty()).then_some(Over::Clear);
        }
        if y >= h - FOOT {
            let fy = h - FOOT + 8.0;
            if !self.items.is_empty() && rect(PAD, fy, 116.0, 32.0).contains(x, y) {
                return Some(Over::Convert);
            }
            if !self.items.is_empty() && rect(PAD + 124.0, fy, 146.0, 32.0).contains(x, y) {
                return Some(Over::Send);
            }
            if rect(w - PAD - 122.0, fy, 122.0, 32.0).contains(x, y) {
                return Some(Over::Phone);
            }
            return None;
        }
        if self.items.is_empty() || x < PAD || x >= w - PAD {
            return None;
        }
        let col = ((x - PAD) / CELL.0) as usize;
        let row = ((y - TOP + self.scroll.x) / CELL.1) as usize;
        let i = row * COLUMNS + col;
        if col < COLUMNS && i < self.items.len() {
            let cx = PAD + col as f32 * CELL.0;
            let cy = TOP + row as f32 * CELL.1 - self.scroll.x;
            if rect(cx + CELL.0 - 26.0, cy + 4.0, 22.0, 22.0).contains(x, y) {
                return Some(Over::Drop(i));
            }
            return Some(Over::Item(i));
        }
        None
    }
}

impl View for Shelf {
    fn size(&self) -> (f32, f32) {
        (COLUMNS as f32 * CELL.0 + PAD * 2.0, TOP + self.view_h() + FOOT)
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
            Over::Clear => Some(Act::ShelfClear),
            Over::Drop(i) => Some(Act::ShelfDrop(i)),
            Over::Item(i) => {
                let p = self.items[i].path.clone();
                if crate::model::is_model(&p) {
                    Some(Act::Preview3D(p))
                } else {
                    Some(Act::OpenFile(p))
                }
            }
            Over::Convert => Some(Act::ConvertMenu),
            Over::Send => Some(Act::PhoneSend),
            Over::Phone => Some(Act::Phone),
        }
    }

    fn wheel(&mut self, notches: f32) -> bool {
        self.scroll.to = (self.scroll.to - notches * CELL.1).clamp(0.0, self.limit());
        true
    }

    fn paint(&mut self, g: &Gfx) {
        let p = pal();
        let (w, h) = self.size();
        g.panel(rect(0.0, 0.0, w, h), 20.0);
        g.text("Dosya Rafı", &g.value, rect(18.0, 0.0, 180.0, TOP), p.text);
        if !self.items.is_empty() {
            let cr = rect(w - 84.0, 9.0, 70.0, 26.0);
            hover_fill(g, cr, 8.0, (self.hover == Some(Over::Clear)) as i32 as f32);
            g.text("Temizle", &g.small, cr, p.faint);
        }
        g.line((PAD, TOP - 1.0), (w - PAD, TOP - 1.0), 1.0, p.text.alpha(0.08));

        let view = self.view_h();
        let scroll = self.scroll.x;
        let hover = self.hover;
        let glow = self.glow.x;
        g.clip(rect(PAD - 2.0, TOP, w - PAD * 2.0 + 4.0, view), || {
            if self.items.is_empty() {
                g.text("İndirilenler'den raf simgesine tıklayarak dosya ekleyebilirsin.", &g.middle, rect(20.0, TOP, w - 40.0, view), p.faint);
                return;
            }
            for (i, item) in self.items.iter().enumerate() {
                let col = (i % COLUMNS) as f32;
                let row = (i / COLUMNS) as f32;
                let x = PAD + col * CELL.0;
                let y = TOP + row * CELL.1 - scroll;
                if y + CELL.1 < TOP || y > TOP + view {
                    continue;
                }
                let on = matches!(hover, Some(Over::Item(n) | Over::Drop(n)) if n == i);
                if on {
                    hover_fill(g, rect(x + 2.0, y + 2.0, CELL.0 - 4.0, CELL.1 - 4.0), 12.0, glow);
                }
                let ir = rect(x + (CELL.0 - 46.0) / 2.0, y + 10.0, 46.0, 46.0);
                if let Some(b) = &item.picture {
                    g.image_round(b, ir, 8.0);
                } else {
                    g.fill(ir, 8.0, p.text.alpha(0.08));
                    g.text("\u{EA90}", &g.icons, ir, p.accent);
                }
                g.text(&item.name, &g.name, rect(x + 4.0, y + 60.0, CELL.0 - 8.0, 34.0), p.text);
                if on {
                    let dr = rect(x + CELL.0 - 26.0, y + 4.0, 22.0, 22.0);
                    hover_fill(g, dr, 7.0, (hover == Some(Over::Drop(i))) as i32 as f32 * 1.5);
                    g.text("\u{E711}", &g.bolt, dr, p.faint);
                }
            }
        });

        g.line((PAD, h - FOOT), (w - PAD, h - FOOT), 1.0, p.text.alpha(0.08));
        let fy = h - FOOT + 8.0;
        if !self.items.is_empty() {
            let b1 = rect(PAD, fy, 116.0, 32.0);
            hover_fill(g, b1, 9.0, if hover == Some(Over::Convert) { glow } else { 0.0 });
            g.text("\u{E740}", &g.icons, rect(b1.left + 4.0, b1.top, 24.0, 32.0), p.accent);
            g.text("Dönüştür", &g.label, rect(b1.left + 30.0, b1.top, 82.0, 32.0), p.text);

            let b2 = rect(PAD + 124.0, fy, 146.0, 32.0);
            hover_fill(g, b2, 9.0, if hover == Some(Over::Send) { glow } else { 0.0 });
            g.text("\u{E8EA}", &g.icons, rect(b2.left + 4.0, b2.top, 24.0, 32.0), p.faint);
            g.text("Telefona gönder", &g.label, rect(b2.left + 30.0, b2.top, 112.0, 32.0), p.text);
        }
        let b3 = rect(w - PAD - 122.0, fy, 122.0, 32.0);
        hover_fill(g, b3, 9.0, if hover == Some(Over::Phone) { glow } else { 0.0 });
        g.text("\u{E8EA}", &g.icons, rect(b3.left + 4.0, b3.top, 24.0, 32.0), p.accent);
        g.text("Telefondan al", &g.label, rect(b3.left + 30.0, b3.top, 88.0, 32.0), p.text);
    }
}
