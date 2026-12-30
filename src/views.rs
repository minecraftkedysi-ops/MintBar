//! Adaların üstünde açılan panellerin ortak parçaları: satırlı menü, ses çubuğu, takvim.
use crate::gfx::*;
use crate::motion::Spring;
use crate::shell::Pin;
use crate::sys::{local_time, Window};
use crate::theme::*;

/// Bir panele tıklanınca yapılacak iş; `main` uygular.
#[derive(Clone)]
pub enum Act {
    Start,
    Focus(Window),
    Close(Vec<Window>),
    NextScreen(Window),
    Launch(String),
    Pin(Pin),
    Unpin(String),
    Output(String),
    Volume(f32),
    Look,
    Tune(usize, f32),
    LookReset,
    Theme(u8),
    Shape(u8),
    Accent(u8),
    SmartHide,
    NoteOpen(u32),
    NoteDrop(u32),
    NoteClear,
    Autostart,
    App(String),
    AppMenu(usize),
    PowerMenu,
    Lock,
    Sleep,
    Restart,
    Shutdown,
    Quit,
    Find(String),
    OpenFile(String),
    Copy(String),
    Mixer,
    Source(usize),
    PickColor,
    Color([u8; 3]),
    Shelf,
    ShelfDrop(usize),
    ShelfClear,
    Files,
    Explorer(String),
    Code(String),
    Settings,
    ConvertMenu,
    Convert(&'static str),
    ConvertStop,
    Phone,
    PhoneSend,
    Keep(String),
    Trash(String),
    TrashUndo,
    Preview3D(String),
}

pub trait View {
    fn size(&self) -> (f32, f32);
    fn paint(&mut self, g: &Gfx);
    fn moved(&mut self, x: f32, y: f32) -> bool;
    fn left(&mut self) -> bool;
    fn step(&mut self, _dt: f32) -> bool {
        false
    }
    fn down(&mut self, _x: f32, _y: f32) -> Option<Act> {
        None
    }
    fn drag(&mut self, _x: f32) -> Option<Act> {
        None
    }
    fn click(&mut self, x: f32, y: f32) -> Option<Act>;
    fn right(&mut self, _x: f32, _y: f32) -> Option<Act> {
        None
    }
    fn wheel(&mut self, _notches: f32) -> bool {
        false
    }
    fn wheel_at(&mut self, _y: f32, notches: f32) -> bool {
        self.wheel(notches)
    }
}

pub fn hover_fill(g: &Gfx, r: Rect, radius: f32, on: f32) {
    if on > 0.0 {
        g.fill(r, round(radius, r.height()), pal().text.mix(pal().accent, 0.6).alpha(0.17 * on.min(1.7)));
    }
}

// ---- Ses / ayar çubuğu ----

pub const SLIDER: f32 = 36.0;

pub struct Slider {
    pub level: Spring,
    held: bool,
    span: (f32, f32),
}

impl Slider {
    pub fn new(level: f32) -> Slider {
        Slider { level: Spring::new(level, 700.0, 0.0), held: false, span: (0.0, 1.0) }
    }

    pub fn set(&mut self, level: f32) {
        self.level.to = level.clamp(0.0, 1.0);
    }

    pub fn press(&mut self, x: f32) -> f32 {
        self.held = true;
        self.follow(x)
    }

    fn follow(&mut self, x: f32) -> f32 {
        let den = (self.span.1 - self.span.0).max(1.0);
        self.set((x - self.span.0) / den);
        self.level.to
    }

    pub fn drag(&mut self, x: f32) -> Option<f32> {
        self.held.then(|| self.follow(x))
    }

    pub fn release(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.level.step(dt);
        self.level.moving()
    }

    pub fn paint(&mut self, g: &Gfx, x: f32, y: f32, w: f32) {
        let v = self.level.x.clamp(0.0, 1.0);
        let middle = y + SLIDER / 2.0;
        let glyph = match v {
            v if v < 0.005 => "\u{E74F}",
            v if v < 0.34 => "\u{E993}",
            v if v < 0.67 => "\u{E994}",
            _ => "\u{E995}",
        };
        g.text(glyph, &g.icons, rect(x + 6.0, y, 26.0, SLIDER), pal().text);
        self.track(g, x + 42.0, x + w - 48.0, middle);
        g.text(&format!("%{:.0}", self.level.to * 100.0), &g.note, rect(x + w - 46.0, y, 38.0, SLIDER), pal().faint);
    }

    pub fn track(&mut self, g: &Gfx, a: f32, b: f32, middle: f32) {
        self.span = (a, b);
        let v = self.level.x.clamp(0.0, 1.0);
        let knob = a + (b - a) * v;
        g.fill(rect(a, middle - 2.0, (b - a).max(4.0), 4.0), 2.0, pal().text.alpha(0.14));
        g.fill(rect(a, middle - 2.0, (knob - a).max(4.0), 4.0), 2.0, pal().accent);
        g.fill(rect(knob - 6.0, middle - 6.0, 12.0, 12.0), 6.0, pal().text);
    }
}

// ---- Satırlı menü ----

pub enum Row {
    Caption(String),
    Item { glyph: &'static str, text: String, note: String, on: bool, act: Act },
    Split(Vec<(String, bool, Act)>),
    Volume,
    Colors(u8),
    Paints(Vec<[u8; 3]>),
    Tune(usize, &'static str, String),
    Mix(usize, String, Option<Bitmap>),
}

pub fn item(glyph: &'static str, text: impl Into<String>, act: Act) -> Row {
    Row::Item { glyph, text: text.into(), note: String::new(), on: false, act }
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Caption(_) => 26.0,
            Row::Item { .. } => 34.0,
            Row::Split(_) | Row::Colors(_) | Row::Paints(_) => 38.0,
            Row::Volume | Row::Tune(..) | Row::Mix(..) => SLIDER,
        }
    }
}

const PAD: f32 = 8.0;

pub struct List {
    rows: Vec<Row>,
    width: f32,
    hover: Option<(usize, usize)>,
    glow: Spring,
    pub slider: Slider,
    pub tunes: Vec<Slider>,
}

impl List {
    pub fn new(width: f32, rows: Vec<Row>, volume: f32) -> List {
        List { rows, width, hover: None, glow: Spring::new(0.0, 500.0, 0.0), slider: Slider::new(volume), tunes: vec![] }
    }

    pub fn replace(&mut self, rows: Vec<Row>) {
        self.rows = rows;
    }

    fn at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if x < PAD || x >= self.width - PAD {
            return None;
        }
        let mut top = PAD;
        for (i, row) in self.rows.iter().enumerate() {
            let h = row.height();
            if y >= top && y < top + h {
                return match row {
                    Row::Caption(_) => None,
                    Row::Split(parts) => Some((i, ((x - PAD) / (self.width - PAD * 2.0) * parts.len() as f32) as usize)),
                    Row::Paints(_) => Some((i, ((x - PAD) / (self.width - PAD * 2.0) * 8.0) as usize)),
                    Row::Colors(_) => Some((i, ((x - PAD) / (self.width - PAD * 2.0) * ACCENTS as f32) as usize)),
                    _ => Some((i, 0)),
                };
            }
            top += h;
        }
        None
    }
}

impl View for List {
    fn size(&self) -> (f32, f32) {
        (self.width, self.rows.iter().map(Row::height).sum::<f32>() + PAD * 2.0)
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
        self.glow.step(dt);
        let tunes = self.tunes.iter_mut().fold(false, |any, t| any | t.step(dt));
        self.slider.step(dt) | self.glow.moving() | tunes
    }

    fn down(&mut self, x: f32, y: f32) -> Option<Act> {
        let (i, _) = self.at(x, y)?;
        match self.rows[i] {
            Row::Volume => Some(Act::Volume(self.slider.press(x))),
            Row::Tune(n, ..) | Row::Mix(n, ..) => self.tunes.get_mut(n).map(|t| Act::Tune(n, t.press(x))),
            _ => None,
        }
    }

    fn drag(&mut self, x: f32) -> Option<Act> {
        let tune = self.tunes.iter_mut().enumerate().find_map(|(n, t)| Some(Act::Tune(n, t.drag(x)?)));
        tune.or_else(|| self.slider.drag(x).map(Act::Volume))
    }

    fn click(&mut self, x: f32, y: f32) -> Option<Act> {
        if self.tunes.iter_mut().fold(self.slider.release(), |any, t| any | t.release()) {
            return None;
        }
        let (i, n) = self.at(x, y)?;
        match &self.rows[i] {
            Row::Item { act, .. } => Some(act.clone()),
            Row::Split(parts) => parts.get(n).map(|p| p.2.clone()),
            Row::Paints(all) => all.get(n).map(|c| Act::Color(*c)),
            Row::Colors(_) => Some(Act::Accent(n as u8)),
            _ => None,
        }
    }

    fn paint(&mut self, g: &Gfx) {
        let (w, h) = self.size();
        g.panel(rect(0.0, 0.0, w, h), 18.0);
        let (x, inner) = (PAD, w - PAD * 2.0);
        let mut y = PAD;
        let glow = self.glow.x;
        for (i, row) in self.rows.iter().enumerate() {
            let lit = |n: usize| if self.hover == Some((i, n)) { glow } else { 0.0 };
            match row {
                Row::Caption(text) => g.text(text, &g.label, rect(x + 10.0, y + 4.0, inner - 20.0, 20.0), pal().faint),
                Row::Item { glyph, text, note, on, .. } => {
                    hover_fill(g, rect(x, y + 1.0, inner, 32.0), 10.0, lit(0));
                    g.text(glyph, &g.icons, rect(x + 6.0, y, 26.0, 34.0), if *on { pal().accent } else { pal().faint });
                    g.text(note, &g.note, rect(x + inner - 88.0, y, if *on { 54.0 } else { 78.0 }, 34.0), pal().faint);
                    let room = if note.is_empty() { if *on { 30.0 } else { 8.0 } } else { 80.0 };
                    g.text(text, &g.body, rect(x + 40.0, y, inner - 40.0 - room, 33.0), pal().text);
                    if *on {
                        g.text("\u{E73E}", &g.bolt, rect(x + inner - 28.0, y, 20.0, 34.0), pal().accent);
                    }
                }
                Row::Split(parts) => {
                    g.fill(rect(x, y + 3.0, inner, 32.0), 10.0, pal().text.alpha(0.05));
                    let each = inner / parts.len().max(1) as f32;
                    for (n, (text, on, _)) in parts.iter().enumerate() {
                        let r = rect(x + n as f32 * each + 2.0, y + 5.0, each - 4.0, 28.0);
                        if *on {
                            g.fill(r, 8.0, pal().text.alpha(0.16));
                        } else {
                            hover_fill(g, r, 8.0, lit(n));
                        }
                        g.text(text, &g.middle, r, if *on { pal().text } else { pal().faint });
                    }
                }
                Row::Paints(all) => {
                    let each = inner / 8.0;
                    for (n, c) in all.iter().enumerate() {
                        let (cx, cy) = (x + (n as f32 + 0.5) * each, y + 19.0);
                        let s = 10.0 + 1.5 * lit(n);
                        let r = rect(cx - s, cy - s, s * 2.0, s * 2.0);
                        g.fill(r, 6.0, crate::picker::ink(*c));
                        g.outline(r, 6.0, 1.0, pal().text.alpha(0.25));
                    }
                }
                Row::Colors(now) => {
                    let each = inner / ACCENTS as f32;
                    for n in 0..ACCENTS {
                        let (cx, cy) = (x + (n as f32 + 0.5) * each, y + 19.0);
                        let s = 9.0 + 1.5 * lit(n);
                        g.fill(rect(cx - s, cy - s, s * 2.0, s * 2.0), s, accent(n));
                        if *now == n as u8 {
                            g.outline(rect(cx - 13.0, cy - 13.0, 26.0, 26.0), 13.0, 1.8, pal().text);
                        }
                        if n == 0 {
                            g.text("\u{E91B}", &g.bolt, rect(cx - s, cy - s, s * 2.0, s * 2.0), Color(0.05, 0.05, 0.06, 1.0));
                        }
                    }
                }
                Row::Mix(n, name, icon) => {
                    match icon {
                        Some(b) => g.image(b, rect(x + 9.0, y + 8.0, 20.0, 20.0), 1.0),
                        None => g.text("\u{E767}", &g.icons, rect(x + 6.0, y, 26.0, SLIDER), pal().faint),
                    }
                    g.text(name, &g.body, rect(x + 40.0, y, 96.0, SLIDER - 1.0), pal().text);
                    if let Some(t) = self.tunes.get_mut(*n) {
                        t.track(g, x + 146.0, x + inner - 56.0, y + SLIDER / 2.0);
                        g.text(&format!("%{:.0}", t.level.to * 100.0), &g.note, rect(x + inner - 50.0, y, 42.0, SLIDER), pal().faint);
                    }
                }
                Row::Volume => self.slider.paint(g, x, y, inner),
                Row::Tune(n, name, value) => {
                    g.text(name, &g.body, rect(x + 10.0, y, 70.0, SLIDER - 1.0), pal().text);
                    if let Some(t) = self.tunes.get_mut(*n) {
                        t.track(g, x + 84.0, x + inner - 56.0, y + SLIDER / 2.0);
                    }
                    g.text(value, &g.note, rect(x + inner - 50.0, y, 42.0, SLIDER), pal().faint);
                }
            }
            y += row.height();
        }
    }
}

// ---- Kısa bilgi: tekerlekle ses, durum yazısı ----

pub struct Bubble {
    pub slider: Slider,
    pub text: Option<String>,
    pub name: Option<String>,
}

impl View for Bubble {
    fn size(&self) -> (f32, f32) {
        (if self.text.is_some() || self.name.is_some() { 330.0 } else { 220.0 }, 44.0)
    }
    fn moved(&mut self, _: f32, _: f32) -> bool {
        false
    }
    fn left(&mut self) -> bool {
        false
    }
    fn step(&mut self, dt: f32) -> bool {
        self.slider.step(dt)
    }
    fn click(&mut self, _: f32, _: f32) -> Option<Act> {
        None
    }
    fn paint(&mut self, g: &Gfx) {
        let (w, h) = self.size();
        g.panel(rect(0.0, 0.0, w, h), 16.0);
        match &self.text {
            Some(t) => g.text(t, &g.middle, rect(12.0, 0.0, w - 24.0, h), pal().text),
            None => {
                let left = if let Some(n) = &self.name {
                    g.text(n, &g.body, rect(16.0, 0.0, 104.0, h - 1.0), pal().text);
                    120.0
                } else {
                    6.0
                };
                self.slider.paint(g, left, 4.0, w - left - 6.0);
            }
        }
    }
}

// ---- Takvim ----

const DAY: f32 = 40.0;
pub const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık",
];
pub const DAYS: [&str; 7] = ["Pazar", "Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi"];

pub struct Calendar {
    year: i32,
    month: i32,
    hover: Option<i32>,
    second: u32,
    slide: Spring,
}

impl Calendar {
    pub fn new() -> Calendar {
        let t = local_time();
        Calendar {
            year: t.year,
            month: t.month as i32 - 1,
            hover: None,
            second: t.second,
            slide: Spring::new(0.0, 380.0, 0.0),
        }
    }

    pub fn tick(&mut self) -> bool {
        let now = local_time().second;
        std::mem::replace(&mut self.second, now) != now
    }

    fn turn(&mut self, by: i32) {
        let n = self.year * 12 + self.month + by;
        (self.year, self.month) = (n.div_euclid(12), n.rem_euclid(12));
        self.slide.jump(by.signum() as f32 * 26.0);
        self.slide.to = 0.0;
    }

    fn at(&self, x: f32, y: f32) -> Option<i32> {
        let (w, _) = self.size();
        if !(98.0..134.0).contains(&y) {
            None
        } else if x > w - 48.0 {
            Some(1)
        } else if x > w - 84.0 {
            Some(0)
        } else {
            Some(2)
        }
    }
}

fn weekday(y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 2 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[m as usize] + d + 6) % 7
}

fn month_days(y: i32, m: i32) -> i32 {
    match m {
        1 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        1 => 28,
        3 | 5 | 8 | 10 => 30,
        _ => 31,
    }
}

impl View for Calendar {
    fn size(&self) -> (f32, f32) {
        (DAY * 7.0 + 32.0, 134.0 + 24.0 + 6.0 * 36.0 + 14.0)
    }

    fn moved(&mut self, x: f32, y: f32) -> bool {
        let now = self.at(x, y);
        std::mem::replace(&mut self.hover, now) != now
    }

    fn left(&mut self) -> bool {
        self.hover.take().is_some()
    }

    fn step(&mut self, dt: f32) -> bool {
        self.slide.step(dt);
        self.slide.moving()
    }

    fn click(&mut self, x: f32, y: f32) -> Option<Act> {
        match self.at(x, y) {
            Some(0) => self.turn(-1),
            Some(1) => self.turn(1),
            Some(_) => {
                let t = local_time();
                self.turn(t.year * 12 + t.month as i32 - 1 - self.year * 12 - self.month);
            }
            None => {}
        }
        None
    }

    fn wheel(&mut self, notches: f32) -> bool {
        self.turn(if notches > 0.0 { -1 } else { 1 });
        true
    }

    fn paint(&mut self, g: &Gfx) {
        let (w, h) = self.size();
        let t = local_time();
        g.panel(rect(0.0, 0.0, w, h), 20.0);
        let clock = format!("{:02}:{:02}", t.hour, t.minute);
        g.text(&clock, &g.big, rect(22.0, 14.0, 130.0, 46.0), pal().text);
        g.text(&format!("{:02}", t.second), &g.search, rect(124.0, 29.0, 40.0, 24.0), pal().faint);
        let today = format!("{} {} {}", t.day, MONTHS[(t.month as usize).saturating_sub(1).min(11)], DAYS[(t.weekday as usize).min(6)]);
        g.text(&today, &g.body, rect(24.0, 62.0, w - 48.0, 20.0), pal().faint);

        g.text(&format!("{} {}", MONTHS[self.month as usize], self.year), &g.value, rect(24.0, 98.0, 170.0, 36.0), pal().text);
        for (n, x, flip) in [(0, w - 80.0, -1.0), (1, w - 48.0, 1.0)] {
            hover_fill(g, rect(x, 101.0, 30.0, 30.0), 9.0, (self.hover == Some(n)) as i32 as f32);
            let (cx, cy) = (x + 15.0, 116.0);
            g.line((cx - 2.5 * flip, cy - 5.0), (cx + 2.5 * flip, cy), 1.6, pal().text);
            g.line((cx + 2.5 * flip, cy), (cx - 2.5 * flip, cy + 5.0), 1.6, pal().text);
        }
        for (i, name) in ["Pt", "Sa", "Ça", "Pe", "Cu", "Ct", "Pz"].iter().enumerate() {
            g.text(name, &g.small, rect(16.0 + i as f32 * DAY, 134.0, DAY, 22.0), pal().faint);
        }
        let first = weekday(self.year, self.month, 1);
        let count = month_days(self.year, self.month);
        let before = month_days(self.year, (self.month + 11) % 12);
        let this_month = self.year == t.year && self.month == t.month as i32 - 1;
        let fade = (1.0 - self.slide.x.abs() / 40.0).clamp(0.0, 1.0);
        g.clip(rect(8.0, 156.0, w - 16.0, h - 160.0), || {
            for i in 0..42 {
                let day = i - first + 1;
                let x = 16.0 + (i % 7) as f32 * DAY + self.slide.x;
                let y = 158.0 + (i / 7) as f32 * 36.0;
                let r = rect(x, y, DAY, 36.0);
                let (text, color) = match day {
                    d if d < 1 => (before + d, pal().text.alpha(0.22)),
                    d if d > count => (d - count, pal().text.alpha(0.22)),
                    d if this_month && d == t.day as i32 => {
                        g.fill(rect(x + 5.0, y + 3.0, 30.0, 30.0), 15.0, pal().accent.alpha(fade));
                        (d, pal().on_accent)
                    }
                    d => (d, if i % 7 >= 5 { pal().faint } else { pal().text }),
                };
                g.text(&text.to_string(), &g.middle, r, color.alpha(fade));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_math() {
        assert_eq!(weekday(2026, 11, 22), 1);
        assert_eq!(weekday(2024, 1, 29), 3);
        assert_eq!(weekday(2027, 0, 1), 4);
        assert_eq!((month_days(2024, 1), month_days(2100, 1), month_days(2026, 8)), (29, 28, 30));
    }
}
