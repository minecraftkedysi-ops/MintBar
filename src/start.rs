//! MintBar Başlat menüsü: Linux .desktop uygulamaları, kategoriler, anında arama ve güç menüsü.
use crate::gfx::*;
use crate::image::{self, Pixels};
use crate::motion::Spring;
use crate::shell::{self, read_setting, write_setting};
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

const COLUMNS: usize = 6;
const CELL_W: f32 = 88.0;
const CELL_H: f32 = 90.0;
const PAD: f32 = 16.0;
const CHIPS: f32 = PAD + 40.0 + 8.0;
const TOP: f32 = CHIPS + 28.0 + 8.0;
const VIEW: f32 = 410.0;
const FOOT: f32 = 48.0;
const ICON: f32 = 34.0;

pub const GROUPS: [&str; 7] = ["Oyun", "Tasarım", "Yazılım", "İnternet", "Ofis", "Araçlar", "Diğer"];

#[derive(Clone)]
pub struct App {
    pub name: String,
    pub id: String,   // .desktop tam yolu
    pub exec: String, // çalıştırılacak komut
    pub key: String,  // dock eşleştirme anahtarı
    pub icon_name: String,
    pub fold: String,
    pub group: usize,
}

impl App {
    pub fn link(&self) -> String {
        self.id.clone()
    }
}

enum Job {
    List,
    Icon(String, String), // (id, icon_name)
}

enum Answer {
    List(Vec<App>),
    Icon(String, Option<Pixels>),
}

static ANSWERS: Mutex<Vec<Answer>> = Mutex::new(Vec::new());

/// Türkçe harfleri arama için düzleştirir.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            'Ğ' | 'ğ' => out.push('g'),
            'Ü' | 'ü' => out.push('u'),
            'Ş' | 'ş' => out.push('s'),
            'Ö' | 'ö' => out.push('o'),
            'Ç' | 'ç' => out.push('c'),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

pub fn rank(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if hay.starts_with(needle) {
        return Some(0);
    }
    if hay.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(needle)) {
        return Some(1);
    }
    if hay.contains(needle) {
        return Some(2);
    }
    None
}

#[derive(PartialEq, Clone, Copy)]
enum Hit {
    Cell(usize),
    Chip(usize),
    Foot(usize),
}

pub struct Start {
    pub apps: Vec<App>,
    shown: Vec<usize>,
    query: String,
    chip: usize, // 0: Hepsi, 1..: GROUPS
    hover: Option<Hit>,
    selected: usize,
    scroll: Spring,
    glow: Spring,
    icons: HashMap<String, Option<Bitmap>>,
    asked: HashSet<String>,
    usage: HashMap<String, u32>,
    jobs: Sender<Job>,
}

impl Start {
    pub fn new(message: u32) -> Start {
        let (jobs, rx) = channel::<Job>();
        let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
            while let Ok(job) = rx.recv() {
                match job {
                    Job::List => {
                        let list = scan_desktop_apps();
                        ANSWERS.lock().unwrap().push(Answer::List(list));
                        sys::notify(message, 0);
                    }
                    Job::Icon(id, icon_name) => {
                        let px = image::icon_pixels(&icon_name, 64);
                        ANSWERS.lock().unwrap().push(Answer::Icon(id, px));
                        sys::notify(message, 0);
                    }
                }
            }
        });
        let _ = jobs.send(Job::List);
        let usage = load_usage();
        Start {
            apps: vec![],
            shown: vec![],
            query: String::new(),
            chip: 0,
            hover: None,
            selected: 0,
            scroll: Spring::new(0.0, 380.0, 0.0),
            glow: Spring::new(0.0, 500.0, 0.0),
            icons: HashMap::new(),
            asked: HashSet::new(),
            usage,
            jobs,
        }
    }

    pub fn open(&mut self) {
        self.query.clear();
        self.chip = 0;
        self.hover = None;
        self.selected = 0;
        self.scroll.jump(0.0);
        self.rebuild();
    }

    pub fn receive(&mut self, g: &Gfx) -> bool {
        let items = std::mem::take(&mut *ANSWERS.lock().unwrap());
        if items.is_empty() {
            return false;
        }
        for ans in items {
            match ans {
                Answer::List(list) => {
                    self.apps = list;
                    self.rebuild();
                }
                Answer::Icon(id, px) => {
                    self.icons.insert(id, px.and_then(|(b, w, h)| g.bitmap(&b, w, h)));
                }
            }
        }
        true
    }

    pub fn record_use(&mut self, id: &str) {
        *self.usage.entry(id.into()).or_insert(0) += 1;
        save_usage(&self.usage);
    }

    pub fn search_hits(&self, query: &str, max: usize) -> Vec<(String, String, Option<Pixels>)> {
        let q = fold(query);
        if q.is_empty() {
            return vec![];
        }
        let mut hits: Vec<(usize, &App)> = self
            .apps
            .iter()
            .filter_map(|a| Some((rank(&a.fold, &q)?, a)))
            .collect();
        hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.fold.cmp(&b.1.fold)));
        hits.into_iter()
            .take(max)
            .map(|(_, a)| (a.name.clone(), a.id.clone(), image::icon_pixels(&a.icon_name, 48)))
            .collect()
    }

    pub fn type_char(&mut self, c: char) -> bool {
        if c.is_control() {
            return false;
        }
        self.query.push(c);
        self.selected = 0;
        self.scroll.jump(0.0);
        self.rebuild();
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.selected = 0;
        self.scroll.jump(0.0);
        self.rebuild();
        true
    }

    pub fn enter(&self) -> Option<Act> {
        let idx = *self.shown.get(self.selected)?;
        Some(Act::App(self.apps[idx].id.clone()))
    }

    pub fn move_sel(&mut self, delta: isize) -> bool {
        if self.shown.is_empty() {
            return false;
        }
        let next = (self.selected as isize + delta).clamp(0, self.shown.len() as isize - 1) as usize;
        if next == self.selected {
            return false;
        }
        self.selected = next;
        let row = (next / COLUMNS) as f32 * CELL_H;
        if row < self.scroll.to {
            self.scroll.to = row;
        } else if row + CELL_H > self.scroll.to + VIEW {
            self.scroll.to = (row + CELL_H - VIEW).max(0.0);
        }
        true
    }

    pub fn app_by_id(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }

    fn rebuild(&mut self) {
        let q = fold(&self.query);
        let mut list: Vec<(usize, u32, usize)> = self
            .apps
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                if self.chip > 0 && q.is_empty() && a.group != self.chip - 1 {
                    return None;
                }
                let r = rank(&a.fold, &q)?;
                let u = self.usage.get(&a.id).copied().unwrap_or(0);
                Some((r, u, i))
            })
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)).then_with(|| self.apps[a.2].fold.cmp(&self.apps[b.2].fold)));
        self.shown = list.into_iter().map(|x| x.2).collect();
        self.scroll.to = self.scroll.to.min(self.limit());
    }

    fn limit(&self) -> f32 {
        let rows = self.shown.len().div_ceil(COLUMNS) as f32;
        (rows * CELL_H - VIEW).max(0.0)
    }

    fn chip_rects(&self) -> Vec<Rect> {
        let labels = std::iter::once("Hepsi").chain(GROUPS.iter().copied());
        let mut x = PAD;
        let mut out = vec![];
        for l in labels {
            let w = (l.chars().count() as f32 * 7.4 + 18.0).max(46.0);
            out.push(rect(x, CHIPS, w, 26.0));
            x += w + 5.0;
        }
        out
    }

    fn at(&self, x: f32, y: f32) -> Option<Hit> {
        let (w, h) = self.size();
        for (i, r) in self.chip_rects().iter().enumerate() {
            if r.contains(x, y) {
                return Some(Hit::Chip(i));
            }
        }
        if y >= h - FOOT {
            let foot_y = h - FOOT + 8.0;
            let rects = [
                rect(PAD, foot_y, 136.0, 32.0),
                rect(PAD + 144.0, foot_y, 98.0, 32.0),
                rect(w - PAD - 170.0, foot_y, 88.0, 32.0),
                rect(w - PAD - 74.0, foot_y, 74.0, 32.0),
            ];
            for (i, r) in rects.iter().enumerate() {
                if r.contains(x, y) {
                    return Some(Hit::Foot(i));
                }
            }
            return None;
        }
        if y >= TOP && y < TOP + VIEW && x >= PAD && x < w - PAD {
            let col = ((x - PAD) / CELL_W) as usize;
            let row = ((y - TOP + self.scroll.x) / CELL_H) as usize;
            let idx = row * COLUMNS + col;
            if col < COLUMNS && idx < self.shown.len() {
                return Some(Hit::Cell(idx));
            }
        }
        None
    }
}

impl View for Start {
    fn size(&self) -> (f32, f32) {
        (COLUMNS as f32 * CELL_W + PAD * 2.0, TOP + VIEW + FOOT)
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
            Hit::Chip(i) => {
                self.chip = i;
                self.scroll.jump(0.0);
                self.rebuild();
                None
            }
            Hit::Cell(i) => Some(Act::App(self.apps[self.shown[i]].id.clone())),
            Hit::Foot(0) => Some(Act::Find(self.query.clone())),
            Hit::Foot(1) => Some(Act::Explorer(String::new())),
            Hit::Foot(2) => Some(Act::Settings),
            Hit::Foot(3) => Some(Act::PowerMenu),
            _ => None,
        }
    }

    fn right(&mut self, x: f32, y: f32) -> Option<Act> {
        if let Some(Hit::Cell(i)) = self.at(x, y) {
            return Some(Act::AppMenu(self.shown[i]));
        }
        None
    }

    fn wheel(&mut self, notches: f32) -> bool {
        self.scroll.to = (self.scroll.to - notches * CELL_H * 1.4).clamp(0.0, self.limit());
        true
    }

    fn paint(&mut self, g: &Gfx) {
        let p = pal();
        let (w, h) = self.size();
        g.panel(rect(0.0, 0.0, w, h), 20.0);

        // Arama kutusu
        let box_r = rect(PAD, PAD, w - PAD * 2.0, 38.0);
        g.fill(box_r, round(12.0, 38.0), p.text.alpha(0.07));
        g.outline(box_r, round(12.0, 38.0), 1.0, p.text.alpha(0.10));
        g.text("\u{E721}", &g.icons, rect(PAD + 8.0, PAD, 28.0, 38.0), p.faint);
        if self.query.is_empty() {
            g.text("Uygulama ara…", &g.search, rect(PAD + 38.0, PAD, box_r.width() - 46.0, 38.0), p.faint);
        } else {
            g.text(&format!("{}|", self.query), &g.search, rect(PAD + 38.0, PAD, box_r.width() - 46.0, 38.0), p.text);
        }

        // Kategori çipleri
        let labels: Vec<&str> = std::iter::once("Hepsi").chain(GROUPS.iter().copied()).collect();
        for (i, r) in self.chip_rects().into_iter().enumerate() {
            let active = self.chip == i && self.query.is_empty();
            if active {
                g.fill(r, round(10.0, 26.0), p.accent.alpha(0.24));
                g.outline(r, round(10.0, 26.0), 1.0, p.accent.alpha(0.55));
            } else {
                hover_fill(g, r, 10.0, if self.hover == Some(Hit::Chip(i)) { self.glow.x } else { 0.0 });
            }
            g.text(labels[i], &g.small, r, if active { p.text } else { p.faint });
        }

        // Uygulama ızgarası
        let scroll = self.scroll.x;
        let hover = self.hover;
        let selected = self.selected;
        let glow = self.glow.x;
        let has_q = !self.query.is_empty();
        let mut need_icons = vec![];
        g.clip(rect(PAD - 2.0, TOP, w - PAD * 2.0 + 4.0, VIEW), || {
            for (i, &app_idx) in self.shown.iter().enumerate() {
                let col = (i % COLUMNS) as f32;
                let row = (i / COLUMNS) as f32;
                let x = PAD + col * CELL_W;
                let y = TOP + row * CELL_H - scroll;
                if y + CELL_H < TOP || y > TOP + VIEW {
                    continue;
                }
                let app = &self.apps[app_idx];
                let r = rect(x + 2.0, y + 2.0, CELL_W - 4.0, CELL_H - 4.0);
                if has_q && i == selected {
                    g.fill(r, round(12.0, r.height()), p.accent.alpha(0.18));
                } else if hover == Some(Hit::Cell(i)) {
                    hover_fill(g, r, 12.0, glow);
                }
                let ir = rect(x + (CELL_W - ICON) / 2.0, y + 12.0, ICON, ICON);
                if let Some(opt) = self.icons.get(&app.id) {
                    if let Some(b) = opt {
                        g.image(b, ir, 1.0);
                    } else {
                        paint_fallback_icon(g, ir, &app.name);
                    }
                } else {
                    paint_fallback_icon(g, ir, &app.name);
                    if self.asked.insert(app.id.clone()) {
                        need_icons.push((app.id.clone(), app.icon_name.clone()));
                    }
                }
                g.text(&app.name, &g.name, rect(x + 4.0, y + 52.0, CELL_W - 8.0, 32.0), p.text);
            }
        });
        for (id, icon_name) in need_icons {
            let _ = self.jobs.send(Job::Icon(id, icon_name));
        }

        // Alt çubuk
        g.line((PAD, h - FOOT), (w - PAD, h - FOOT), 1.0, p.text.alpha(0.08));
        let fy = h - FOOT + 8.0;
        let buttons = [
            (0, rect(PAD, fy, 136.0, 32.0), "\u{E721}", "Dosyalarda ara"),
            (1, rect(PAD + 144.0, fy, 98.0, 32.0), "\u{E8B7}", "Dosyalar"),
            (2, rect(w - PAD - 170.0, fy, 88.0, 32.0), "\u{E713}", "Ayarlar"),
            (3, rect(w - PAD - 74.0, fy, 74.0, 32.0), "\u{E7E8}", "Güç"),
        ];
        for (i, r, glyph, label) in buttons {
            hover_fill(g, r, 9.0, if self.hover == Some(Hit::Foot(i)) { self.glow.x } else { 0.0 });
            g.text(glyph, &g.icons, rect(r.left + 4.0, r.top, 24.0, r.height()), p.faint);
            g.text(label, &g.label, rect(r.left + 28.0, r.top, r.width() - 32.0, r.height()), p.text);
        }
    }
}

fn paint_fallback_icon(g: &Gfx, r: Rect, name: &str) {
    let p = pal();
    g.fill(r, round(9.0, r.height()), p.text.alpha(0.10));
    let ch = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    g.text(&ch, &g.value, r, p.accent);
}

fn scan_desktop_apps() -> Vec<App> {
    let home = shell::home_dir();
    let dirs = [
        home.join(".local/share/applications"),
        Path::new("/usr/share/applications").to_path_buf(),
        Path::new("/usr/local/share/applications").to_path_buf(),
        Path::new("/var/lib/flatpak/exports/share/applications").to_path_buf(),
        home.join(".local/share/flatpak/exports/share/applications"),
    ];
    let mut seen = HashSet::new();
    let mut out = vec![];
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(file_name) = p.file_name().map(|f| f.to_string_lossy().into_owned()) else { continue };
            if !seen.insert(file_name.clone()) {
                continue;
            }
            if let Some(app) = parse_desktop(&p) {
                out.push(app);
            }
        }
    }
    out.sort_by(|a, b| a.fold.cmp(&b.fold));
    out
}

fn parse_desktop(path: &Path) -> Option<App> {
    let text = fs::read_to_string(path).ok()?;
    let (mut in_entry, mut name, mut name_tr, mut exec, mut icon, mut cats, mut wm_class) =
        (false, String::new(), String::new(), String::new(), String::new(), String::new(), String::new());
    let (mut nodisplay, mut hidden, mut typ) = (false, false, String::new());

    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = l.strip_prefix("Name[tr]=") {
            name_tr = v.into();
        } else if let Some(v) = l.strip_prefix("Name=") {
            name = v.into();
        } else if let Some(v) = l.strip_prefix("Exec=") {
            exec = v.into();
        } else if let Some(v) = l.strip_prefix("Icon=") {
            icon = v.into();
        } else if let Some(v) = l.strip_prefix("Categories=") {
            cats = v.to_lowercase();
        } else if let Some(v) = l.strip_prefix("StartupWMClass=") {
            wm_class = v.to_lowercase();
        } else if let Some(v) = l.strip_prefix("Type=") {
            typ = v.into();
        } else if l == "NoDisplay=true" {
            nodisplay = true;
        } else if l == "Hidden=true" {
            hidden = true;
        }
    }
    if nodisplay || hidden || typ != "Application" || exec.is_empty() {
        return None;
    }
    let display_name = if !name_tr.is_empty() { name_tr } else { name };
    if display_name.is_empty() {
        return None;
    }
    let group = classify(&cats, &display_name);
    let key = if !wm_class.is_empty() {
        shell::normalize_key(&wm_class)
    } else {
        let bin = exec.split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("");
        shell::normalize_key(bin)
    };
    Some(App {
        fold: fold(&display_name),
        name: display_name,
        id: path.to_string_lossy().into_owned(),
        exec,
        key,
        icon_name: icon,
        group,
    })
}

fn classify(cats: &str, name: &str) -> usize {
    let f = fold(name);
    if cats.contains("game") || ["steam", "lutris", "heroic", "minecraft"].iter().any(|w| f.contains(w)) {
        0
    } else if cats.contains("graphics") || cats.contains("audiovideo") || ["gimp", "blender", "inkscape", "obs"].iter().any(|w| f.contains(w)) {
        1
    } else if cats.contains("development") || cats.contains("ide") || ["code", "terminal", "ucbirim", "git"].iter().any(|w| f.contains(w)) {
        2
    } else if cats.contains("network") || cats.contains("webbrowser") || ["firefox", "chrome", "brave", "discord", "telegram", "spotify"].iter().any(|w| f.contains(w)) {
        3
    } else if cats.contains("office") || ["libreoffice", "writer", "calc", "impress", "not"].iter().any(|w| f.contains(w)) {
        4
    } else if cats.contains("system") || cats.contains("settings") || cats.contains("utility") {
        5
    } else {
        6
    }
}

fn load_usage() -> HashMap<String, u32> {
    let mut map = HashMap::new();
    if let Some(text) = read_setting("SikKullanilanlar") {
        for l in text.lines() {
            if let Some((k, v)) = l.split_once('\t') {
                if let Ok(n) = v.parse() {
                    map.insert(k.into(), n);
                }
            }
        }
    }
    map
}

fn save_usage(map: &HashMap<String, u32>) {
    let mut pairs: Vec<(&String, &u32)> = map.iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(a.1));
    let text: Vec<String> = pairs.into_iter().take(60).map(|(k, v)| format!("{k}\t{v}")).collect();
    write_setting("SikKullanilanlar", &text.join("\n"));
}
