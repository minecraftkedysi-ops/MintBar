//! Alt + Boşluk: dosya, uygulama, hesap makinesi, TCMB döviz ve pano geçmişi tek kutuda.
use crate::calc::{self, Line};
use crate::clip;
use crate::gfx::*;
use crate::image::Pixels;
use crate::index::{self, Answer, Hit};
use crate::motion::Spring;
use crate::rates;
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

const WIDTH: f32 = 660.0;
const INPUT: f32 = 56.0;
const CHIPS: f32 = 36.0;
const TOP: f32 = INPUT + CHIPS + 4.0;
const ROW: f32 = 46.0;
const HEAD: f32 = 28.0;
const VIEW: f32 = 8.0 * ROW + 2.0 * HEAD;
const FOOT: f32 = 30.0;
const CLIPS: usize = index::KINDS.len();

static ANSWER: Mutex<Option<(u64, Answer)>> = Mutex::new(None);

pub struct AppHit {
    pub name: String,
    pub id: String,
    pub icon: Option<Bitmap>,
}

enum Row {
    Head(String, bool),
    Say(&'static str),
    Sum(Line),
    App(usize),
    File(Hit),
    Clip(String),
}

impl Row {
    fn height(&self) -> f32 {
        if matches!(self, Row::Head(..)) { HEAD } else { ROW }
    }
    fn live(&self) -> bool {
        !matches!(self, Row::Head(..) | Row::Say(_))
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Over {
    Chip(usize),
    Row(usize),
    Clear,
}

pub struct Find {
    pub query: String,
    kind: usize,
    rows: Vec<Row>,
    apps: Vec<AppHit>,
    answer: Answer,
    selected: usize,
    hover: Option<Over>,
    glow: Spring,
    scroll: Spring,
    turn: u64,
    jobs: Sender<(u64, String, usize)>,
}

impl Find {
    pub fn new(message: u32) -> Find {
        let (jobs, inbox) = channel::<(u64, String, usize)>();
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            while let Ok(first) = inbox.recv() {
                let mut last = first;
                for next in inbox.try_iter() {
                    last = next;
                }
                let answer = index::search(&last.1, last.2);
                *ANSWER.lock().unwrap() = Some((last.0, answer));
                sys::notify(message, 0);
            }
        });
        Find {
            query: String::new(),
            kind: 0,
            rows: vec![],
            apps: vec![],
            answer: Answer::default(),
            selected: 0,
            hover: None,
            glow: Spring::new(0.0, 500.0, 0.0),
            scroll: Spring::new(0.0, 380.0, 0.0),
            turn: 0,
            jobs,
        }
    }

    pub fn open(&mut self, initial: String, app_hits: Vec<(String, String, Option<Pixels>)>, g: &Gfx, msg: u32) {
        index::warm();
        rates::refresh(msg);
        self.query = initial;
        self.kind = 0;
        self.selected = 0;
        self.scroll.jump(0.0);
        self.hover = None;
        self.set_apps(app_hits, g);
        self.trigger_search();
        self.rebuild();
    }

    pub fn set_apps(&mut self, app_hits: Vec<(String, String, Option<Pixels>)>, g: &Gfx) {
        self.apps = app_hits
            .into_iter()
            .map(|(name, id, px)| AppHit { name, id, icon: px.and_then(|(b, w, h)| g.bitmap(&b, w, h)) })
            .collect();
    }

    pub fn receive(&mut self) -> bool {
        if let Some((turn, ans)) = ANSWER.lock().unwrap().take() {
            if turn == self.turn {
                self.answer = ans;
                self.rebuild();
                return true;
            }
        }
        self.rebuild();
        true
    }

    pub fn type_char(&mut self, c: char, app_hits: Vec<(String, String, Option<Pixels>)>, g: &Gfx) -> bool {
        if c.is_control() {
            return false;
        }
        self.query.push(c);
        self.set_apps(app_hits, g);
        self.trigger_search();
        self.rebuild();
        true
    }

    pub fn backspace(&mut self, app_hits: Vec<(String, String, Option<Pixels>)>, g: &Gfx) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.set_apps(app_hits, g);
        self.trigger_search();
        self.rebuild();
        true
    }

    pub fn move_sel(&mut self, dir: isize) -> bool {
        let live: Vec<usize> = self.rows.iter().enumerate().filter(|(_, r)| r.live()).map(|(i, _)| i).collect();
        if live.is_empty() {
            return false;
        }
        let cur = live.iter().position(|&i| i == self.selected).unwrap_or(0);
        let next = (cur as isize + dir).clamp(0, live.len() as isize - 1) as usize;
        self.selected = live[next];
        let y = self.row_y(self.selected);
        if y < self.scroll.to {
            self.scroll.to = y;
        } else if y + ROW > self.scroll.to + VIEW {
            self.scroll.to = (y + ROW - VIEW).max(0.0);
        }
        true
    }

    pub fn enter(&self) -> Option<Act> {
        self.act_for(self.selected)
    }

    fn trigger_search(&mut self) {
        self.turn += 1;
        if self.kind < CLIPS {
            let _ = self.jobs.send((self.turn, self.query.clone(), self.kind));
        }
    }

    fn rebuild(&mut self) {
        let mut rows = vec![];
        if self.kind == CLIPS {
            let hist = clip::history();
            let q = crate::start::fold(&self.query);
            let matching: Vec<String> = hist
                .into_iter()
                .filter(|s| q.is_empty() || crate::start::fold(s).contains(&q))
                .collect();
            rows.push(Row::Head("Pano geçmişi".into(), !matching.is_empty()));
            if matching.is_empty() {
                rows.push(Row::Say("Kopyalanmış metin yok."));
            } else {
                for s in matching {
                    rows.push(Row::Clip(s));
                }
            }
        } else {
            let tbl = rates::table();
            let sums = calc::solve(&self.query, &tbl.rates);
            if !sums.is_empty() {
                rows.push(Row::Head("Hesap ve döviz".into(), false));
                for l in sums {
                    rows.push(Row::Sum(l));
                }
            }
            if !self.apps.is_empty() && self.kind == 0 {
                rows.push(Row::Head("Uygulamalar".into(), false));
                for i in 0..self.apps.len() {
                    rows.push(Row::App(i));
                }
            }
            if !self.answer.hits.is_empty() {
                rows.push(Row::Head(if self.query.is_empty() { "Son dosyalar".into() } else { "Dosyalar".into() }, false));
                for h in &self.answer.hits {
                    rows.push(Row::File(h.clone()));
                }
            } else if self.answer.scanning {
                rows.push(Row::Say("Dosyalar taranıyor…"));
            } else if rows.is_empty() {
                rows.push(Row::Say("Sonuç bulunamadı."));
            }
        }
        self.rows = rows;
        self.selected = self.rows.iter().position(Row::live).unwrap_or(0);
        self.scroll.to = self.scroll.to.min(self.limit());
    }

    fn total_h(&self) -> f32 {
        self.rows.iter().map(Row::height).sum()
    }

    fn limit(&self) -> f32 {
        (self.total_h() - VIEW).max(0.0)
    }

    fn row_y(&self, idx: usize) -> f32 {
        self.rows.iter().take(idx).map(Row::height).sum()
    }

    fn chip_rects(&self) -> Vec<Rect> {
        let mut x = 16.0;
        let mut out = vec![];
        for l in index::KINDS.iter().copied().chain(std::iter::once("Pano")) {
            let w = (l.chars().count() as f32 * 7.6 + 20.0).max(52.0);
            out.push(rect(x, INPUT + 4.0, w, 26.0));
            x += w + 6.0;
        }
        out
    }

    fn at(&self, x: f32, y: f32) -> Option<Over> {
        for (i, r) in self.chip_rects().iter().enumerate() {
            if r.contains(x, y) {
                return Some(Over::Chip(i));
            }
        }
        if y < TOP || y >= TOP + VIEW {
            return None;
        }
        let mut ry = TOP - self.scroll.x;
        for (i, row) in self.rows.iter().enumerate() {
            let h = row.height();
            if y >= ry && y < ry + h {
                if let Row::Head(_, true) = row {
                    if x > WIDTH - 90.0 {
                        return Some(Over::Clear);
                    }
                }
                return row.live().then_some(Over::Row(i));
            }
            ry += h;
        }
        None
    }

    fn act_for(&self, i: usize) -> Option<Act> {
        match self.rows.get(i)? {
            Row::Sum(l) => Some(Act::Copy(l.copy.clone())),
            Row::App(n) => self.apps.get(*n).map(|a| Act::App(a.id.clone())),
            Row::File(h) => Some(if crate::model::is_model(&h.path) {
                Act::Preview3D(h.path.clone())
            } else {
                Act::OpenFile(h.path.clone())
            }),
            Row::Clip(s) => Some(Act::Copy(s.clone())),
            _ => None,
        }
    }
}

impl View for Find {
    fn size(&self) -> (f32, f32) {
        (WIDTH, TOP + VIEW + FOOT)
    }

    fn moved(&mut self, x: f32, y: f32) -> bool {
        let now = self.at(x, y);
        if now == self.hover {
            return false;
        }
        self.hover = now;
        if let Some(Over::Row(i)) = now {
            self.selected = i;
        }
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
            Over::Chip(i) => {
                self.kind = i;
                self.scroll.jump(0.0);
                self.trigger_search();
                self.rebuild();
                None
            }
            Over::Clear => {
                clip::clear();
                self.rebuild();
                None
            }
            Over::Row(i) => self.act_for(i),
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

        g.text("\u{E721}", &g.icons, rect(16.0, 8.0, 32.0, 40.0), p.accent);
        if self.query.is_empty() {
            g.text("Dosya, uygulama, hesap (3x5, 100 dolar) ya da pano…", &g.search, rect(52.0, 8.0, w - 68.0, 40.0), p.faint);
        } else {
            g.text(&format!("{}|", self.query), &g.search, rect(52.0, 8.0, w - 68.0, 40.0), p.text);
        }
        g.line((16.0, INPUT - 1.0), (w - 16.0, INPUT - 1.0), 1.0, p.text.alpha(0.08));

        let labels: Vec<&str> = index::KINDS.iter().copied().chain(std::iter::once("Pano")).collect();
        for (i, r) in self.chip_rects().into_iter().enumerate() {
            let active = self.kind == i;
            if active {
                g.fill(r, round(9.0, 26.0), p.accent.alpha(0.24));
                g.outline(r, round(9.0, 26.0), 1.0, p.accent.alpha(0.55));
            } else {
                hover_fill(g, r, 9.0, if self.hover == Some(Over::Chip(i)) { self.glow.x } else { 0.0 });
            }
            g.text(labels[i], &g.small, r, if active { p.text } else { p.faint });
        }

        let scroll = self.scroll.x;
        g.clip(rect(8.0, TOP, w - 16.0, VIEW), || {
            let mut y = TOP - scroll;
            for (i, row) in self.rows.iter().enumerate() {
                let rh = row.height();
                if y + rh >= TOP && y <= TOP + VIEW {
                    let sel = row.live() && i == self.selected;
                    if sel {
                        g.fill(rect(12.0, y + 2.0, w - 24.0, rh - 4.0), round(10.0, rh - 4.0), p.accent.alpha(0.18));
                    }
                    match row {
                        Row::Head(title, can_clear) => {
                            g.text(title, &g.tiny, rect(22.0, y + 4.0, w - 120.0, rh - 4.0), p.faint);
                            if *can_clear {
                                let cr = rect(w - 86.0, y + 2.0, 68.0, 22.0);
                                hover_fill(g, cr, 7.0, (self.hover == Some(Over::Clear)) as i32 as f32);
                                g.text("Temizle", &g.small, cr, p.faint);
                            }
                        }
                        Row::Say(msg) => g.text(msg, &g.middle, rect(20.0, y, w - 40.0, rh), p.faint),
                        Row::Sum(l) => {
                            g.text("=", &g.value, rect(24.0, y, 26.0, rh), p.accent);
                            g.text(&l.text, &g.search, rect(52.0, y, w - 180.0, rh), p.text);
                            g.text(&l.note, &g.note, rect(w - 130.0, y, 106.0, rh), p.faint);
                        }
                        Row::App(n) => {
                            if let Some(a) = self.apps.get(*n) {
                                let ir = rect(22.0, y + 9.0, 28.0, 28.0);
                                if let Some(b) = &a.icon {
                                    g.image(b, ir, 1.0);
                                } else {
                                    g.fill(ir, 8.0, p.text.alpha(0.1));
                                }
                                g.text(&a.name, &g.body, rect(60.0, y, w - 140.0, rh), p.text);
                                g.text("Uygulama", &g.note, rect(w - 110.0, y, 86.0, rh), p.faint);
                            }
                        }
                        Row::File(f) => {
                            let glyph = if f.folder { "\u{E8B7}" } else { "\u{EA90}" };
                            g.text(glyph, &g.icons, rect(20.0, y, 30.0, rh), if f.folder { p.accent } else { p.faint });
                            g.text(&f.name, &g.body, rect(56.0, y + 4.0, w - 160.0, 20.0), p.text);
                            g.text(&f.path, &g.tiny, rect(56.0, y + 24.0, w - 160.0, 16.0), p.faint);
                            if !f.folder {
                                g.text(&size_text(f.size), &g.note, rect(w - 104.0, y, 80.0, rh), p.faint);
                            }
                        }
                        Row::Clip(s) => {
                            let one = s.replace('\n', " ");
                            g.text("\u{E8C8}", &g.icons, rect(20.0, y, 30.0, rh), p.faint);
                            g.text(&one, &g.body, rect(56.0, y, w - 84.0, rh), p.text);
                        }
                    }
                }
                y += rh;
            }
        });

        g.line((16.0, h - FOOT), (w - 16.0, h - FOOT), 1.0, p.text.alpha(0.08));
        g.text("Enter aç / kopyala    ↑↓ seç    Esc kapat", &g.small, rect(16.0, h - FOOT, w - 32.0, FOOT), p.faint);
    }
}

pub fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
