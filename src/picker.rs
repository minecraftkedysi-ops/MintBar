//! Renk seçici: ekranın resmini dondurur, farenin altını büyütür, tıklanan rengi kopyalar.
use crate::gfx::*;
use crate::shell::{read_setting, write_setting};
use crate::sys::*;
use crate::theme::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub type Rgb = [u8; 3];

pub static PICKING: AtomicBool = AtomicBool::new(false);

const LENS: f32 = 132.0;
const FOOT: f32 = 44.0;
const EDGE: f32 = 8.0;
const KEEP: usize = 8;

pub fn hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn rgb(c: Rgb) -> String {
    format!("rgb({}, {}, {})", c[0], c[1], c[2])
}

pub fn hsl(c: Rgb) -> String {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let (light, gap) = ((high + low) / 2.0, high - low);
    let (mut hue, mut full) = (0.0, 0.0);
    if gap > 0.0 {
        full = gap / (1.0 - (2.0 * light - 1.0).abs());
        hue = 60.0
            * if high == r {
                ((g - b) / gap).rem_euclid(6.0)
            } else if high == g {
                (b - r) / gap + 2.0
            } else {
                (r - g) / gap + 4.0
            };
    }
    format!("hsl({:.0}, {:.0}%, {:.0}%)", hue.round() % 360.0, full * 100.0, light * 100.0)
}

pub fn ink(c: Rgb) -> Color {
    Color(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0)
}

pub fn recent() -> Vec<Rgb> {
    let text = read_setting("Renkler").unwrap_or_default();
    let read = |s: &str| {
        let n = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
        Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
    };
    text.split(' ').filter_map(read).take(KEEP).collect()
}

pub fn remember(c: Rgb) {
    let mut all = recent();
    all.retain(|o| *o != c);
    all.insert(0, c);
    all.truncate(KEEP);
    write_setting("Renkler", &all.into_iter().map(hex).collect::<Vec<_>>().join(" "));
}

pub struct Picker {
    dpy: *mut Display,
    pub lens_win: Window,
    lens_surf: Option<Surface>,
    shot: Surface,
    origin: Point,
    pub at: Point,
    cells: i32,
    pub dirty: bool,
    cross: Cursor,
}

impl Picker {
    pub fn new(dpy: *mut Display, root: Window, lens_win: Window, screens: &[crate::shell::Monitor]) -> Option<Picker> {
        let mut left = i32::MAX;
        let mut top = i32::MAX;
        let mut right = i32::MIN;
        let mut bottom = i32::MIN;
        for s in screens {
            left = left.min(s.area.left);
            top = top.min(s.area.top);
            right = right.max(s.area.right);
            bottom = bottom.max(s.area.bottom);
        }
        let origin = Point { x: left, y: top };
        let shot = Surface::of_screen(dpy, root, origin, right - left, bottom - top)?;
        let at = crate::shell::cursor_pos(dpy, root);
        let cross = unsafe {
            let cur = XCreateFontCursor(dpy, XC_crosshair);
            XGrabPointer(
                dpy,
                root,
                0,
                (ButtonPressMask | ButtonReleaseMask | PointerMotionMask) as u32,
                GrabModeAsync,
                GrabModeAsync,
                0,
                cur,
                CurrentTime,
            );
            XMapRaised(dpy, lens_win);
            XFlush(dpy);
            cur
        };
        PICKING.store(true, Relaxed);
        Some(Picker { dpy, lens_win, lens_surf: None, shot, origin, at, cells: 11, dirty: true, cross })
    }

    pub fn moved(&mut self, p: Point) {
        self.at = p;
        self.dirty = true;
    }

    pub fn zoom(&mut self, notches: f32) {
        self.cells = (self.cells - 4 * notches.signum() as i32).clamp(7, 23);
        self.dirty = true;
    }

    fn pixel(&self, x: i32, y: i32) -> Option<Rgb> {
        self.shot.pixel(x - self.origin.x, y - self.origin.y)
    }

    pub fn color(&self) -> Rgb {
        self.pixel(self.at.x, self.at.y).unwrap_or_default()
    }

    pub fn paint(&mut self, g: &mut Gfx, screens: &[crate::shell::Monitor]) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let Some(mon) = screens.iter().find(|s| s.area.contains(self.at)).or_else(|| screens.first()) else { return };
        let scale = mon.scale;
        g.scale = scale;
        let px = |v: f32| (v * scale).ceil() as i32;
        let (w, h) = (px(LENS + EDGE * 2.0), px(LENS + FOOT + EDGE * 2.0));
        if self.lens_surf.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.lens_surf = Surface::new(w, h);
        }
        let Some(s) = &self.lens_surf else { return };
        let now = self.color();
        g.draw(s, |g| {
            g.shift(EDGE, EDGE);
            g.panel(rect(0.0, 0.0, LENS, LENS + FOOT), 16.0);
            let (each, half) = ((LENS - 12.0) / self.cells as f32, self.cells / 2);
            for y in 0..self.cells {
                for x in 0..self.cells {
                    if let Some(c) = self.pixel(self.at.x + x - half, self.at.y + y - half) {
                        let snap = |i: i32| ((EDGE + 6.0 + i as f32 * each) * scale).round() / scale - EDGE;
                        g.fill(rect(snap(x), snap(y), snap(x + 1) - snap(x), snap(y + 1) - snap(y)), 0.0, ink(c));
                    }
                }
            }
            let mid = 6.0 + half as f32 * each;
            g.outline(rect(mid - 1.0, mid - 1.0, each + 2.0, each + 2.0), 2.0, 3.0, Color(0.0, 0.0, 0.0, 0.8));
            g.outline(rect(mid - 1.0, mid - 1.0, each + 2.0, each + 2.0), 2.0, 1.4, Color(1.0, 1.0, 1.0, 1.0));
            g.fill(rect(10.0, LENS + 9.0, 26.0, 26.0), 8.0, ink(now));
            g.outline(rect(10.0, LENS + 9.0, 26.0, 26.0), 8.0, 1.0, pal().text.alpha(0.3));
            g.text(&hex(now), &g.value, rect(46.0, LENS + 9.0, LENS - 50.0, 26.0), pal().text);
        });
        let gap = px(16.0);
        let x = if self.at.x + gap + w > mon.area.right { self.at.x - gap - w } else { self.at.x + gap };
        let y = if self.at.y + gap + h > mon.area.bottom { self.at.y - gap - h } else { self.at.y + gap };
        g.push(self.dpy, self.lens_win, s, Point { x, y }, 1.0);
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        PICKING.store(false, Relaxed);
        unsafe {
            XUngrabPointer(self.dpy, CurrentTime);
            XUnmapWindow(self.dpy, self.lens_win);
            if self.cross != 0 {
                XFreeCursor(self.dpy, self.cross);
            }
            XFlush(self.dpy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_names() {
        assert_eq!(hex([255, 136, 0]), "#FF8800");
        assert_eq!(hsl([255, 136, 0]), "hsl(32, 100%, 50%)");
        assert_eq!(hsl([255, 0, 1]), "hsl(0, 100%, 50%)");
        assert_eq!(hsl([128, 128, 128]), "hsl(0, 0%, 50%)");
        assert_eq!(hsl([0, 0, 255]), "hsl(240, 100%, 50%)");
    }
}
