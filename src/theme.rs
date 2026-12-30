//! Renkler ve köşe biçimi: koyu, açık, cam ve Linux Mint duvar kâğıdından renk alan görünüm.
use crate::gfx::Color;
use crate::image;
use crate::shell::Look;
use std::cell::Cell;
use std::process::Command;

pub const LIGHT: u8 = 1;
pub const GLASS: u8 = 2;
pub const WALLPAPER: u8 = 3;
pub const THEMES: [&str; 4] = ["Koyu", "Açık", "Cam", "Duvar"];
pub const SHAPES: [&str; 3] = ["Yumuşak", "Kapsül", "Köşeli"];

/// Vurgu renkleri; ilki duvar kâğıdından gelir, ikincisi Linux Mint yeşili.
pub const ACCENTS: usize = 7;
const COLORS: [Color; ACCENTS - 1] = [
    MINT,
    Color(0.40, 0.68, 1.00, 1.0),
    Color(0.69, 0.56, 1.00, 1.0),
    Color(1.00, 0.52, 0.72, 1.0),
    Color(1.00, 0.67, 0.36, 1.0),
    Color(0.92, 0.92, 0.94, 1.0),
];
const MINT: Color = Color(0.45, 0.86, 0.66, 1.0);

#[derive(Clone, Copy)]
pub struct Palette {
    pub surface: Color,
    pub raised: Color,
    pub panel: Color,
    pub edge: Color,
    pub text: Color,
    pub faint: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub shape: u8,
}

thread_local! {
    static NOW: Cell<Palette> = const { Cell::new(DARK) };
    static WALL: Cell<Option<Color>> = const { Cell::new(None) };
}

const DARK: Palette = Palette {
    surface: Color(0.105, 0.105, 0.118, 1.0),
    raised: Color(0.20, 0.20, 0.225, 1.0),
    panel: Color(0.095, 0.095, 0.106, 1.0),
    edge: Color(1.0, 1.0, 1.0, 0.13),
    text: Color(0.95, 0.95, 0.96, 1.0),
    faint: Color(0.95, 0.95, 0.96, 0.58),
    good: MINT,
    warn: Color(0.97, 0.74, 0.36, 1.0),
    bad: Color(0.96, 0.42, 0.40, 1.0),
    accent: MINT,
    on_accent: Color(0.07, 0.09, 0.10, 1.0),
    shape: 0,
};

const BRIGHT: Palette = Palette {
    surface: Color(0.965, 0.965, 0.975, 1.0),
    raised: Color(1.0, 1.0, 1.0, 1.0),
    panel: Color(0.975, 0.975, 0.985, 1.0),
    edge: Color(0.0, 0.0, 0.0, 0.12),
    text: Color(0.10, 0.10, 0.12, 1.0),
    faint: Color(0.10, 0.10, 0.12, 0.62),
    good: Color(0.08, 0.60, 0.38, 1.0),
    warn: Color(0.80, 0.50, 0.05, 1.0),
    bad: Color(0.84, 0.22, 0.20, 1.0),
    accent: MINT,
    on_accent: Color(1.0, 1.0, 1.0, 1.0),
    shape: 0,
};

pub fn pal() -> Palette {
    NOW.get()
}

pub fn round(radius: f32, height: f32) -> f32 {
    match pal().shape {
        1 => (radius * 1.3).min(height / 2.0),
        2 => (radius * 0.3).max(2.0),
        _ => radius.min(height / 2.0),
    }
}

pub fn island_radius(height: f32) -> f32 {
    match pal().shape {
        1 => height / 2.0,
        2 => 6.0,
        _ => 19f32.min(height * 0.38),
    }
}

pub fn accent(n: usize) -> Color {
    if n == 0 { wall() } else { COLORS[(n - 1).min(COLORS.len() - 1)] }
}

pub fn forget_wallpaper() {
    WALL.set(None);
}

pub fn apply(look: &Look) {
    let mut p = if look.theme == LIGHT { BRIGHT } else { DARK };
    p.accent = accent(look.accent as usize);
    if look.theme == LIGHT {
        p.accent = p.accent.mix(Color(0.0, 0.0, 0.0, 1.0), 0.38);
    }
    if look.theme == WALLPAPER {
        let deep = wall().mix(Color(0.03, 0.03, 0.04, 1.0), 0.82);
        p.surface = deep;
        p.panel = deep.mix(Color(0.0, 0.0, 0.0, 1.0), 0.12);
        p.raised = wall().mix(Color(0.05, 0.05, 0.06, 1.0), 0.64);
    }
    if look.theme == GLASS {
        p.edge = Color(1.0, 1.0, 1.0, 0.26);
    }
    p.surface.3 = look.opacity;
    p.panel.3 = look.opacity.max(0.975);
    p.shape = look.shape;
    NOW.set(p);
}

fn wall() -> Color {
    if let Some(c) = WALL.get() {
        return c;
    }
    let c = read_wallpaper().unwrap_or(MINT);
    WALL.set(Some(c));
    c
}

fn read_wallpaper() -> Option<Color> {
    let schemas = [
        ("org.cinnamon.desktop.background", "picture-uri"),
        ("org.gnome.desktop.background", "picture-uri"),
        ("org.mate.background", "picture-filename"),
    ];
    for (schema, key) in schemas {
        let Ok(out) = Command::new("gsettings").args(["get", schema, key]).output() else { continue };
        if !out.status.success() {
            continue;
        }
        let raw = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string();
        let path = decode_uri(raw.strip_prefix("file://").unwrap_or(&raw));
        if let Some((pixels, ..)) = image::from_file(&path, 96) {
            return main_color(&pixels);
        }
    }
    None
}

fn decode_uri(s: &str) -> String {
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

/// Resimdeki en baskın canlı renk; renksiz resimde yok.
fn main_color(pixels: &[u8]) -> Option<Color> {
    let mut hues = [(0f32, 0f32, 0f32, 0f32); 12];
    for p in pixels.chunks(4) {
        let (b, g, r) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        let span = high - low;
        if span < 0.08 {
            continue;
        }
        let hue = if high == r { (g - b) / span } else if high == g { 2.0 + (b - r) / span } else { 4.0 + (r - g) / span };
        let slot = &mut hues[((hue.rem_euclid(6.0) * 2.0) as usize).min(11)];
        let weight = span * span;
        *slot = (slot.0 + weight, slot.1 + r * weight, slot.2 + g * weight, slot.3 + b * weight);
    }
    let best = hues.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    if best.0 < pixels.len() as f32 / 4.0 * 0.0001 {
        return None;
    }
    let (r, g, b) = (best.1 / best.0, best.2 / best.0, best.3 / best.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let calm = |c: f32| {
        let pure = (c - low) / (high - low).max(0.001);
        0.95 * (1.0 - 0.52 * (1.0 - pure))
    };
    Some(Color(calm(r), calm(g), calm(b), 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_color() {
        let blue: Vec<u8> = [120, 60, 20, 255].repeat(100);
        let c = main_color(&blue).unwrap();
        assert!(c.2 > c.1 && c.1 > c.0 && c.2 > 0.9);
        assert!(main_color(&[90, 90, 90, 255].repeat(100)).is_none());
    }
}
