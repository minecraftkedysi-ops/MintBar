//! Ortadaki ada: MintBar Başlat düğmesi, sabitlenmiş ve açık Linux uygulamaları.
use crate::gfx::*;
use crate::image;
use crate::motion::*;
use crate::shell::{self, AppWindow, Pin};
use crate::sys::{Display, Window};
use crate::theme::*;
use crate::views::Act;
use std::time::Instant;

const PAD: f32 = 9.0;
const SPLIT: f32 = 11.0;
pub const HEADROOM: f32 = 76.0;
pub const LABEL_ROOM: f32 = 22.0;

pub struct Item {
    pub key: String, // Başlat düğmesinde boş
    pub name: String,
    pub link: Option<String>,
    pub icon_name: String,
    pub windows: Vec<Window>,
    pub icon: Option<Bitmap>,
    presence: Spring,
    active: Spring,
    open: Spring,
    hop: Hop,
    launched: Option<Instant>,
    slide: Spring,
}

impl Item {
    fn new(key: String, name: String, link: Option<String>, icon_name: String, icon: Option<Bitmap>, presence: f32) -> Item {
        Item {
            key,
            name,
            link,
            icon_name,
            windows: vec![],
            icon,
            presence: Spring::new(presence, 360.0, 0.1),
            active: Spring::new(0.0, 420.0, 0.0),
            open: Spring::new(0.0, 380.0, 0.0),
            hop: Hop::default(),
            launched: None,
            slide: Spring::new(0.0, 560.0, 0.08),
        }
    }
}

pub struct Dock {
    pub items: Vec<Item>,
    mouse: Spring,
    hover: Spring,
    label: Spring,
    label_text: String,
    label_w: f32,
    label_x: f32,
    front: Window,
    icon: f32,
    cell: f32,
    grow: f32,
    pressed: Option<f32>,
    dragged: Option<String>,
    drag_x: f32,
    lift: Spring,
    over: Option<usize>,
    at_x: f32,
    plate: Spring,
    push: Spring,
}

impl Dock {
    pub fn new(g: &Gfx, pins: Vec<Pin>) -> Dock {
        let mut items = vec![Item::new(String::new(), "MintBar Başlat".into(), None, String::new(), None, 1.0)];
        for p in pins {
            let icon = pin_icon(g, &p);
            items.push(Item::new(p.key, p.name, Some(p.link), p.icon, icon, 1.0));
        }
        Dock {
            items,
            mouse: Spring::new(0.0, 1400.0, 0.0),
            hover: Spring::new(0.0, 320.0, 0.12),
            label: Spring::new(0.0, 420.0, 0.0),
            label_text: String::new(),
            label_w: 0.0,
            label_x: 0.0,
            front: 0,
            icon: 34.0,
            cell: 47.0,
            grow: 0.75,
            pressed: None,
            dragged: None,
            drag_x: 0.0,
            lift: Spring::new(0.0, 500.0, 0.2),
            over: None,
            at_x: 0.0,
            plate: Spring::new(0.0, 900.0, 0.12),
            push: Spring::new(0.0, 1500.0, 0.25),
        }
    }

    pub fn set_look(&mut self, look: &shell::Look) {
        self.icon = (look.height - 12.0).min(40.0);
        self.cell = self.icon + 12.0;
        self.grow = look.grow;
    }

    fn warp(&self, x: f32) -> f32 {
        warp(x, self.mouse.x, self.hover.x * self.grow)
    }

    pub fn down(&mut self, x: f32) {
        self.pressed = Some(x);
        self.push.to = 1.0;
    }

    pub fn drag(&mut self, x: f32) -> bool {
        if self.dragged.is_none() {
            let Some(from) = self.pressed.filter(|p| (x - p).abs() > 7.0) else { return false };
            let Some(i) = self.at(from).filter(|i| *i > 0) else { return false };
            self.dragged = Some(self.items[i].key.clone());
            self.hover.to = 0.0;
            self.label.to = 0.0;
            self.lift.to = 1.0;
            self.push.to = 0.0;
        }
        self.drag_x = x;
        let Some(from) = self.items.iter().position(|i| Some(&i.key) == self.dragged.as_ref()) else { return true };
        let half = self.total() / 2.0;
        let to = (((x + half - self.split()) / self.cell) as usize).clamp(1, self.items.len() - 1);
        if to != from {
            let item = self.items.remove(from);
            self.items.insert(to, item);
            let (range, by) = if to > from { (from..to, self.cell) } else { (to + 1..from + 1, -self.cell) };
            self.items[range].iter_mut().for_each(|i| i.slide.nudge(by));
        }
        true
    }

    pub fn drop(&mut self) -> bool {
        self.pressed = None;
        self.push.to = 0.0;
        let Some(key) = self.dragged.take() else { return false };
        let center = self.center_of(&key);
        if let Some(i) = self.items.iter_mut().find(|i| i.key == key) {
            i.slide.nudge(self.drag_x - center);
        }
        self.lift.to = 0.0;
        true
    }

    pub fn pinned_list(&self) -> Vec<Pin> {
        self.items
            .iter()
            .skip(1)
            .filter_map(|i| {
                let link = i.link.as_ref()?;
                Some(Pin {
                    name: i.name.clone(),
                    link: link.clone(),
                    key: i.key.clone(),
                    icon: i.icon_name.clone(),
                })
            })
            .collect()
    }

    pub fn sync(&mut self, dpy: *mut Display, g: &Gfx, open: &[AppWindow], front: Window) -> bool {
        let mut changed = false;
        for item in self.items.iter_mut().skip(1) {
            let now: Vec<Window> = open.iter().filter(|w| w.key == item.key).map(|w| w.hwnd).collect();
            if now.len() != item.windows.len() {
                changed = true;
            }
            if !now.is_empty() || item.launched.is_some_and(|t| t.elapsed().as_secs() > 8) {
                item.launched = None;
                item.hop.again = false;
            }
            if item.icon.is_none() {
                if let Some(&w) = now.first() {
                    item.icon = load_window_icon(dpy, g, w, &item.key);
                }
            }
            item.windows = now;
            item.open.to = item.windows.len().min(3) as f32;
            item.presence.to = if item.windows.is_empty() && item.link.is_none() { 0.0 } else { 1.0 };
        }
        for w in open {
            if !self.items.iter().any(|i| i.key == w.key) {
                let icon = load_window_icon(dpy, g, w.hwnd, &w.key);
                let name = nice_app_name(&w.key, &w.title);
                let mut item = Item::new(w.key.clone(), name, None, w.key.clone(), icon, 0.0);
                item.windows = open.iter().filter(|o| o.key == w.key).map(|o| o.hwnd).collect();
                item.open.to = item.windows.len().min(3) as f32;
                item.presence.to = 1.0;
                self.items.push(item);
                changed = true;
            }
        }
        self.focus(front) || changed
    }

    pub fn focus(&mut self, front: Window) -> bool {
        let mut changed = false;
        for i in &mut self.items {
            let to = i.windows.contains(&front) as i32 as f32;
            changed |= i.active.to != to;
            i.active.to = to;
        }
        self.front = front;
        changed
    }

    pub fn set_pins(&mut self, g: &Gfx, pins: &[Pin]) {
        for i in self.items.iter_mut().skip(1) {
            i.link = pins.iter().find(|p| p.key == i.key).map(|p| p.link.clone());
        }
        for p in pins {
            if !self.items.iter().any(|i| i.key == p.key) {
                let at = self.items.iter().rposition(|i| i.link.is_some()).map_or(1, |n| n + 1);
                let mut item = Item::new(p.key.clone(), p.name.clone(), Some(p.link.clone()), p.icon.clone(), pin_icon(g, p), 0.0);
                item.presence.to = 1.0;
                self.items.insert(at, item);
            }
        }
    }

    fn total(&self) -> f32 {
        self.items.iter().map(|i| i.presence.x.max(0.0) * self.cell).sum::<f32>() + self.split()
    }

    fn split(&self) -> f32 {
        if self.items.len() > 1 { SPLIT } else { 0.0 }
    }

    pub fn room(&self) -> f32 {
        self.items.len() as f32 * self.cell + SPLIT + 2.0 * (PAD + warp_room() * 1.3 + 130.0)
    }

    pub fn body(&self) -> (f32, f32) {
        let half = self.total() / 2.0 + PAD;
        (self.warp(-half), self.warp(half))
    }

    fn center_of(&self, key: &str) -> f32 {
        let mut x = -self.total() / 2.0;
        for (idx, item) in self.items.iter().enumerate() {
            if idx == 1 {
                x += self.split();
            }
            let w = item.presence.x.max(0.0) * self.cell;
            if item.key == key {
                return x + w / 2.0;
            }
            x += w;
        }
        0.0
    }

    pub fn at(&self, mx: f32) -> Option<usize> {
        let mut x = -self.total() / 2.0;
        for (idx, item) in self.items.iter().enumerate() {
            if idx == 1 {
                x += self.split();
            }
            let w = item.presence.x.max(0.0) * self.cell;
            let (l, r) = (self.warp(x), self.warp(x + w));
            if mx >= l && mx < r {
                return Some(idx);
            }
            x += w;
        }
        None
    }

    pub fn hover(&mut self, g: &Gfx, x: f32) -> bool {
        self.at_x = x;
        if self.dragged.is_some() {
            return true;
        }
        let was_off = self.hover.to == 0.0;
        if was_off {
            self.mouse.jump(x);
        } else {
            self.mouse.to = x;
        }
        self.hover.to = 1.0;
        let now = self.at(x);
        if now != self.over {
            self.over = now;
            if let Some(i) = now {
                let cx = self.center_of(&self.items[i].key);
                if was_off {
                    self.plate.jump(cx);
                } else {
                    self.plate.to = cx;
                }
                self.label_text = self.items[i].name.clone();
                self.label_w = g.layout(&self.label_text, &g.small, 20.0).map_or(72.0, |l| l.1);
                self.label_x = self.warp(cx);
                self.label.to = 1.0;
            } else {
                self.label.to = 0.0;
            }
        } else if let Some(i) = now {
            let cx = self.center_of(&self.items[i].key);
            self.label_x = self.warp(cx);
        }
        true
    }

    pub fn leave(&mut self) -> bool {
        self.over = None;
        self.hover.to = 0.0;
        self.label.to = 0.0;
        self.push.to = 0.0;
        true
    }

    pub fn click(&mut self, dpy: *mut Display, x: f32) -> Option<Act> {
        let i = self.at(x)?;
        if i == 0 {
            return Some(Act::Start);
        }
        let item = &mut self.items[i];
        if let Some(&w) = item.windows.first() {
            if item.windows.contains(&self.front) && item.windows.len() == 1 && !shell::is_minimized(dpy, w) {
                shell::minimize_window(dpy, w);
                return None;
            }
            // Birden çok pencere varsa sıradakine geç
            let target = if let Some(pos) = item.windows.iter().position(|&win| win == self.front) {
                item.windows[(pos + 1) % item.windows.len()]
            } else {
                w
            };
            return Some(Act::Focus(target));
        }
        if let Some(link) = item.link.clone() {
            item.hop.again = true;
            item.hop.start();
            item.launched = Some(Instant::now());
            return Some(Act::Launch(link));
        }
        None
    }

    pub fn item_at(&self, x: f32) -> Option<&Item> {
        self.items.get(self.at(x)?)
    }

    pub fn item_x(&self, i: usize) -> f32 {
        let Some(it) = self.items.get(i) else { return 0.0 };
        self.warp(self.center_of(&it.key))
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut any = false;
        for s in [&mut self.mouse, &mut self.hover, &mut self.label, &mut self.lift, &mut self.plate, &mut self.push] {
            s.step(dt);
            any |= s.moving();
        }
        for i in &mut self.items {
            i.presence.step(dt);
            i.active.step(dt);
            i.open.step(dt);
            i.slide.step(dt);
            i.hop.step(dt);
            any |= i.presence.moving() || i.active.moving() || i.open.moving() || i.slide.moving() || i.hop.moving();
        }
        self.items.retain(|i| i.key.is_empty() || i.presence.to > 0.0 || i.presence.x > 0.02);
        any
    }

    pub fn paint(&self, g: &Gfx, top: f32, height: f32) {
        let p = pal();
        let (left, right) = self.body();
        g.island(rect(left, top, right - left, height), self.hover.x * 0.25);

        // Başlat ile uygulamalar arasındaki ayırıcı çizgi
        if self.items.len() > 1 {
            let sx = self.warp(-self.total() / 2.0 + self.cell + SPLIT / 2.0);
            g.line((sx, top + 11.0), (sx, top + height - 11.0), 1.0, p.text.alpha(0.14));
        }

        // Üstüne gelinen simge altlığı
        if self.hover.x > 0.02 && self.over.is_some() && self.dragged.is_none() {
            let cx = self.warp(self.plate.x);
            let s = self.icon + 6.0;
            g.fill(
                rect(cx - s / 2.0, top + (height - s) / 2.0, s, s),
                round(11.0, s),
                p.text.alpha(0.10 * self.hover.x),
            );
        }

        let mut x = -self.total() / 2.0;
        let mut dragged_draw = None;
        for (idx, item) in self.items.iter().enumerate() {
            if idx == 1 {
                x += self.split();
            }
            let w = item.presence.x.max(0.0) * self.cell;
            let a = self.warp(x);
            let b = self.warp(x + w);
            let scale = if w > 0.01 { (b - a) / self.cell } else { 0.0 };
            let cx = (a + b) / 2.0 + item.slide.x;
            let is_drag = self.dragged.as_deref() == Some(item.key.as_str());
            if is_drag {
                dragged_draw = Some((idx, item));
            } else {
                self.paint_item(g, idx, item, cx, top, height, scale);
            }
            x += w;
        }
        if let Some((idx, item)) = dragged_draw {
            self.paint_item(g, idx, item, self.drag_x, top - 6.0 * self.lift.x, height, 1.08);
        }

        // Etiket balonu
        if self.label.x > 0.02 && !self.label_text.is_empty() {
            let lw = (self.label_w + 20.0).clamp(48.0, 220.0);
            let lh = 24.0;
            let lx = self.label_x - lw / 2.0;
            let ly = top - LABEL_ROOM - lh - 6.0 * self.hover.x * self.grow;
            let a = self.label.x.clamp(0.0, 1.0);
            g.fill(rect(lx, ly, lw, lh), round(8.0, lh), p.panel.alpha(a * 0.96));
            g.outline(rect(lx, ly, lw, lh), round(8.0, lh), 1.0, p.edge.alpha(a));
            g.text(&self.label_text, &g.small, rect(lx + 4.0, ly, lw - 8.0, lh), p.text.alpha(a));
        }
    }

    fn paint_item(&self, g: &Gfx, idx: usize, item: &Item, cx: f32, top: f32, height: f32, scale: f32) {
        let p = pal();
        let press = if self.over == Some(idx) { self.push.x * 2.0 } else { 0.0 };
        let sz = (self.icon * scale.clamp(0.1, 1.75) - press).max(4.0);
        let rise = (sz - self.icon).max(0.0) * 0.55 + item.hop.y;
        let cy = top + height / 2.0 - rise;
        let r = rect(cx - sz / 2.0, cy - sz / 2.0, sz, sz);
        let alpha = item.presence.x.clamp(0.0, 1.0);

        if idx == 0 {
            g.mint_logo(r, p.accent.alpha(alpha));
        } else if let Some(b) = &item.icon {
            g.image(b, r, alpha);
        } else {
            g.fill(r, round(9.0, sz), p.text.alpha(0.12 * alpha));
            let ch = item.name.chars().next().unwrap_or('?').to_uppercase().to_string();
            g.text(&ch, &g.value, r, p.text.alpha(alpha));
        }

        // Açık pencere noktaları
        let open = item.open.x;
        if open > 0.05 && idx > 0 {
            let dot_y = top + height - 4.5;
            let active = item.active.x;
            let dot_w = 4.5 + active * 9.0;
            let col = p.text.mix(p.accent, active).alpha(open.min(1.0) * (0.48 + 0.52 * active));
            g.fill(rect(cx - dot_w / 2.0, dot_y - 1.5, dot_w, 3.0), 1.5, col);
        }
    }
}

fn pin_icon(g: &Gfx, p: &Pin) -> Option<Bitmap> {
    if !p.icon.is_empty() {
        if let Some((px, w, h)) = image::icon_pixels(&p.icon, 64) {
            return g.bitmap(&px, w, h);
        }
    }
    if let Some((px, w, h)) = image::icon_pixels(&p.key, 64) {
        return g.bitmap(&px, w, h);
    }
    None
}

fn load_window_icon(dpy: *mut Display, g: &Gfx, win: Window, key: &str) -> Option<Bitmap> {
    if let Some((px, w, h)) = shell::window_icon(dpy, win, 64) {
        return g.bitmap(&px, w, h);
    }
    if let Some((px, w, h)) = image::icon_pixels(key, 64) {
        return g.bitmap(&px, w, h);
    }
    None
}

fn nice_app_name(key: &str, title: &str) -> String {
    if !key.is_empty() && !key.starts_with("win-") {
        let mut chars = key.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    if !title.is_empty() {
        return title.chars().take(24).collect();
    }
    "Uygulama".into()
}
