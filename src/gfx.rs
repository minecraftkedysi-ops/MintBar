//! Çizim motoru: Cairo + PangoCairo ile bellekteki ARGB32 yüzeye çizer, saydam X11 penceresine basar.
use crate::sys::*;
use crate::theme::{island_radius, pal, round};
use std::cell::Cell;
use std::f64::consts::PI;
use std::ffi::{c_double, c_int, c_void, CString};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

impl Color {
    pub fn alpha(self, a: f32) -> Color {
        Color(self.0, self.1, self.2, self.3 * a)
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let f = |a: f32, b: f32| a + (b - a) * t.clamp(0.0, 1.0);
        Color(f(self.0, o.0), f(self.1, o.1), f(self.2, o.2), f(self.3, o.3))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }
    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { left: x, top: y, right: x + w, bottom: y + h }
}

/// Bellekteki ARGB32 (küçük uçta premultiplied BGRA) çizim yüzeyi.
pub struct Surface {
    pub raw: *mut cairo_surface_t,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        let (w, h) = (w.max(1), h.max(1));
        let raw = unsafe { cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h) };
        if raw.is_null() {
            return None;
        }
        Some(Surface { raw, w, h })
    }

    /// X11 ekran görüntüsü (renk seçici için).
    pub fn of_screen(dpy: *mut Display, root: Window, from: Point, w: i32, h: i32) -> Option<Surface> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let img = unsafe { XGetImage(dpy, root, from.x, from.y, w as u32, h as u32, !0u64, ZPixmap) };
        if img.is_null() {
            return None;
        }
        let s = Surface::new(w, h)?;
        unsafe {
            cairo_surface_flush(s.raw);
            let dst = cairo_image_surface_get_data(s.raw);
            let dst_stride = cairo_image_surface_get_stride(s.raw) as usize;
            let src = (*img).data as *const u8;
            let src_stride = (*img).bytes_per_line as usize;
            let bpp = ((*img).bits_per_pixel / 8) as usize;
            if !dst.is_null() && !src.is_null() && bpp >= 3 {
                for y in 0..h as usize {
                    let srow = std::slice::from_raw_parts(src.add(y * src_stride), w as usize * bpp);
                    let drow = std::slice::from_raw_parts_mut(dst.add(y * dst_stride), w as usize * 4);
                    for x in 0..w as usize {
                        drow[x * 4] = srow[x * bpp];
                        drow[x * 4 + 1] = srow[x * bpp + 1];
                        drow[x * 4 + 2] = srow[x * bpp + 2];
                        drow[x * 4 + 3] = 255;
                    }
                }
            }
            cairo_surface_mark_dirty(s.raw);
            XDestroyImage(img);
        }
        Some(s)
    }

    /// [R, G, B]
    pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        unsafe {
            cairo_surface_flush(self.raw);
            let data = cairo_image_surface_get_data(self.raw);
            let stride = cairo_image_surface_get_stride(self.raw) as usize;
            if data.is_null() {
                return None;
            }
            let p = data.add(y as usize * stride + x as usize * 4);
            Some([*p.add(2), *p.add(1), *p])
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { cairo_surface_destroy(self.raw) };
        }
    }
}

/// Önbelleğe alınmış resim (premultiplied BGRA32).
pub struct Bitmap {
    _data: Vec<u8>,
    raw: *mut cairo_surface_t,
    pub w: u32,
    pub h: u32,
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { cairo_surface_destroy(self.raw) };
        }
    }
}

#[derive(Clone, Copy)]
pub struct Font {
    pub size: f32,
    pub weight: i32,
    pub align: i32,
    pub wrap: bool,
    pub vcenter: bool,
    pub is_icon: bool,
}

pub struct TextLayout {
    pub text: String,
    pub font: Font,
    pub width: f32,
    pub height: f32,
    pub max_w: f32,
}

pub struct Gfx {
    cr: Cell<*mut cairo_t>,
    at: Cell<(f32, f32)>,
    pub scale: f32,
    pub icons: Font,
    pub bolt: Font,
    pub value: Font,
    pub clock: Font,
    pub small: Font,
    pub label: Font,
    pub body: Font,
    pub note: Font,
    pub middle: Font,
    pub search: Font,
    pub big: Font,
    pub name: Font,
    pub para: Font,
    pub tiny: Font,
}

impl Gfx {
    pub fn new(scale: f32) -> Gfx {
        let mk = |size, weight, align, wrap, vcenter, is_icon| Font { size, weight, align, wrap, vcenter, is_icon };
        let (n, s, l) = (PANGO_WEIGHT_NORMAL, PANGO_WEIGHT_SEMIBOLD, PANGO_WEIGHT_LIGHT);
        let (left, center, right) = (PANGO_ALIGN_LEFT, PANGO_ALIGN_CENTER, PANGO_ALIGN_RIGHT);
        Gfx {
            cr: Cell::new(std::ptr::null_mut()),
            at: Cell::new((0.0, 0.0)),
            scale: scale.max(0.5),
            icons: mk(14.0, n, center, false, true, true),
            bolt: mk(10.5, n, center, false, true, true),
            value: mk(13.0, s, left, false, true, false),
            clock: mk(16.5, s, center, false, true, false),
            small: mk(11.0, n, center, false, true, false),
            label: mk(12.0, n, left, false, true, false),
            body: mk(13.0, n, left, false, true, false),
            note: mk(12.0, n, right, false, true, false),
            middle: mk(12.5, n, center, false, true, false),
            search: mk(15.0, n, left, false, true, false),
            big: mk(38.0, l, left, false, true, false),
            name: mk(11.0, n, center, true, false, false),
            para: mk(12.0, n, left, true, false, false),
            tiny: mk(11.0, n, left, false, true, false),
        }
    }

    pub fn draw(&self, s: &Surface, paint: impl FnOnce(&Gfx)) {
        unsafe {
            let cr = cairo_create(s.raw);
            if cr.is_null() {
                return;
            }
            cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);
            cairo_paint(cr);
            cairo_set_operator(cr, CAIRO_OPERATOR_OVER);
            self.cr.set(cr);
            self.shift(0.0, 0.0);
            paint(self);
            self.cr.set(std::ptr::null_mut());
            cairo_destroy(cr);
            cairo_surface_flush(s.raw);
        }
    }

    /// Bellekteki yüzeyi saydam X11 penceresine basar.
    pub fn push(&self, dpy: *mut Display, win: Window, s: &Surface, at: Point, alpha: f32) {
        unsafe {
            XMoveResizeWindow(dpy, win, at.x, at.y, s.w.max(1) as u32, s.h.max(1) as u32);
            let fmt = XRenderFindStandardFormat(dpy, PictStandardARGB32);
            if fmt.is_null() {
                return;
            }
            let screen = XDefaultScreenOfDisplay(dpy);
            let target = cairo_xlib_surface_create_with_xrender_format(dpy, win, screen, fmt, s.w, s.h);
            if target.is_null() {
                return;
            }
            let cr = cairo_create(target);
            cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
            cairo_set_source_surface(cr, s.raw, 0.0, 0.0);
            let a = alpha.clamp(0.0, 1.0);
            if a >= 0.999 {
                cairo_paint(cr);
            } else {
                cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);
                cairo_paint(cr);
                cairo_set_operator(cr, CAIRO_OPERATOR_OVER);
                cairo_set_source_surface(cr, s.raw, 0.0, 0.0);
                cairo_paint_with_alpha(cr, a as f64);
            }
            cairo_destroy(cr);
            cairo_surface_destroy(target);
            XFlush(dpy);
        }
    }

    pub fn shift(&self, x: f32, y: f32) {
        self.at.set((x, y));
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        let s = self.scale as f64;
        unsafe {
            cairo_identity_matrix(cr);
            cairo_translate(cr, x as f64 * s, y as f64 * s);
            cairo_scale(cr, s, s);
        }
    }

    pub fn moved_by(&self, x: f32, y: f32, paint: impl FnOnce()) {
        let (x0, y0) = self.at.get();
        self.shift(x0 + x, y0 + y);
        paint();
        self.shift(x0, y0);
    }

    fn set_color(&self, c: Color) {
        let cr = self.cr.get();
        if !cr.is_null() {
            unsafe { cairo_set_source_rgba(cr, c.0 as f64, c.1 as f64, c.2 as f64, c.3 as f64) };
        }
    }

    fn rounded_path(&self, r: Rect, radius: f32) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        let (x, y, w, h) = (r.left as f64, r.top as f64, r.width() as f64, r.height() as f64);
        let rad = (radius as f64).clamp(0.0, (w / 2.0).min(h / 2.0));
        unsafe {
            cairo_new_sub_path(cr);
            if rad <= 0.1 {
                cairo_rectangle(cr, x, y, w, h);
            } else {
                cairo_arc(cr, x + w - rad, y + rad, rad, -PI / 2.0, 0.0);
                cairo_arc(cr, x + w - rad, y + h - rad, rad, 0.0, PI / 2.0);
                cairo_arc(cr, x + rad, y + h - rad, rad, PI / 2.0, PI);
                cairo_arc(cr, x + rad, y + rad, rad, PI, 1.5 * PI);
                cairo_close_path(cr);
            }
        }
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        unsafe {
            cairo_new_path(cr);
            self.rounded_path(r, radius);
            self.set_color(c);
            cairo_fill(cr);
        }
    }

    pub fn outline(&self, r: Rect, radius: f32, width: f32, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        unsafe {
            cairo_new_path(cr);
            self.rounded_path(r, radius);
            self.set_color(c);
            cairo_set_line_width(cr, width as f64);
            cairo_stroke(cr);
        }
    }

    pub fn panel(&self, r: Rect, radius: f32) {
        self.body(r, round(radius, r.height()), pal().panel);
    }

    pub fn island(&self, r: Rect, glow: f32) {
        let p = pal();
        let raised = Color(p.raised.0, p.raised.1, p.raised.2, p.surface.3);
        self.body(r, island_radius(r.height()), p.surface.mix(raised, glow * 0.6));
    }

    fn body(&self, r: Rect, radius: f32, color: Color) {
        for i in 1..=4 {
            let g = i as f32 - 0.5;
            let out = Rect { left: r.left - g, top: r.top - g, right: r.right + g, bottom: r.bottom + g };
            self.outline(out, radius + g, 1.0, Color(0.0, 0.0, 0.0, 0.20 - 0.045 * i as f32));
        }
        self.fill(r, radius, color);
        let line = Rect { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
        self.outline(line, (radius - 0.5).max(0.0), 1.0, pal().edge);
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        unsafe {
            cairo_new_path(cr);
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
            cairo_set_line_width(cr, width as f64);
            self.set_color(c);
            cairo_move_to(cr, a.0 as f64, a.1 as f64);
            cairo_line_to(cr, b.0 as f64, b.1 as f64);
            cairo_stroke(cr);
        }
    }

    pub fn clip(&self, r: Rect, paint: impl FnOnce()) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        unsafe {
            cairo_save(cr);
            cairo_new_path(cr);
            cairo_rectangle(cr, r.left as f64, r.top as f64, r.width() as f64, r.height() as f64);
            cairo_clip(cr);
            paint();
            cairo_restore(cr);
        }
    }

    /// Tepeden başlayıp saat yönünde dolan halka.
    pub fn ring(&self, x: f32, y: f32, radius: f32, part: f32, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        unsafe {
            cairo_new_path(cr);
            cairo_set_line_width(cr, 2.5);
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            self.set_color(pal().text.alpha(0.12));
            cairo_arc(cr, x as f64, y as f64, radius as f64, 0.0, 2.0 * PI);
            cairo_stroke(cr);

            let part = part.clamp(0.0, 1.0);
            if part < 0.005 {
                return;
            }
            cairo_new_path(cr);
            self.set_color(c);
            let start = -PI / 2.0;
            cairo_arc(cr, x as f64, y as f64, radius as f64, start, start + part as f64 * 2.0 * PI);
            cairo_stroke(cr);
        }
    }

    pub fn text(&self, s: &str, f: &Font, r: Rect, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() || s.is_empty() || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        if f.is_icon && self.draw_icon(s, r, c) {
            return;
        }
        unsafe {
            let layout = make_pango_layout(cr, s, *f, r.width(), r.height());
            let (mut tw, mut th) = (0, 0);
            pango_layout_get_pixel_size(layout, &mut tw, &mut th);
            let dy = if f.vcenter { ((r.height() - th as f32) / 2.0).max(-2.0) } else { 0.0 };
            cairo_save(cr);
            cairo_rectangle(cr, r.left as f64, r.top as f64, r.width() as f64, r.height() as f64);
            cairo_clip(cr);
            self.set_color(c);
            cairo_move_to(cr, r.left as f64, (r.top + dy) as f64);
            pango_cairo_show_layout(cr, layout);
            cairo_restore(cr);
            g_object_unref(layout as *mut c_void);
        }
    }

    pub fn layout(&self, s: &str, f: &Font, height: f32) -> Option<(TextLayout, f32)> {
        let (w, h) = measure_text(s, *f, 1000.0, height)?;
        Some((TextLayout { text: s.into(), font: *f, width: w, height: h, max_w: 1000.0 }, w))
    }

    pub fn prose(&self, s: &str, size: f32, bold: bool, center: bool, width: f32) -> Option<(TextLayout, f32)> {
        let f = Font {
            size,
            weight: if bold { PANGO_WEIGHT_SEMIBOLD } else { PANGO_WEIGHT_NORMAL },
            align: if center { PANGO_ALIGN_CENTER } else { PANGO_ALIGN_LEFT },
            wrap: true,
            vcenter: false,
            is_icon: false,
        };
        let (w, h) = measure_text(s, f, width, 10_000.0)?;
        Some((TextLayout { text: s.into(), font: f, width: w, height: h, max_w: width }, h))
    }

    pub fn draw_layout(&self, l: &TextLayout, x: f32, y: f32, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        unsafe {
            let layout = make_pango_layout(cr, &l.text, l.font, l.max_w, l.height + 8.0);
            cairo_save(cr);
            self.set_color(c);
            cairo_move_to(cr, x as f64, y as f64);
            pango_cairo_show_layout(cr, layout);
            cairo_restore(cr);
            g_object_unref(layout as *mut c_void);
        }
    }

    pub fn bitmap(&self, pixels: &[u8], w: u32, h: u32) -> Option<Bitmap> {
        if w == 0 || h == 0 || pixels.len() < (w * h * 4) as usize {
            return None;
        }
        let mut data = pixels[..(w * h * 4) as usize].to_vec();
        let raw = unsafe {
            cairo_image_surface_create_for_data(
                data.as_mut_ptr(),
                CAIRO_FORMAT_ARGB32,
                w as c_int,
                h as c_int,
                (w * 4) as c_int,
            )
        };
        if raw.is_null() {
            return None;
        }
        Some(Bitmap { _data: data, raw, w, h })
    }

    pub fn image_round(&self, b: &Bitmap, r: Rect, radius: f32) {
        let cr = self.cr.get();
        if cr.is_null() || b.w == 0 || b.h == 0 || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        unsafe {
            cairo_save(cr);
            cairo_new_path(cr);
            self.rounded_path(r, radius);
            cairo_clip(cr);
            cairo_translate(cr, r.left as f64, r.top as f64);
            cairo_scale(cr, r.width() as f64 / b.w as f64, r.height() as f64 / b.h as f64);
            cairo_set_source_surface(cr, b.raw, 0.0, 0.0);
            cairo_paint(cr);
            cairo_restore(cr);
        }
    }

    pub fn image(&self, b: &Bitmap, r: Rect, alpha: f32) {
        let cr = self.cr.get();
        if cr.is_null() || b.w == 0 || b.h == 0 || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        unsafe {
            cairo_save(cr);
            cairo_translate(cr, r.left as f64, r.top as f64);
            cairo_scale(cr, r.width() as f64 / b.w as f64, r.height() as f64 / b.h as f64);
            cairo_set_source_surface(cr, b.raw, 0.0, 0.0);
            if alpha >= 0.999 {
                cairo_paint(cr);
            } else {
                cairo_paint_with_alpha(cr, alpha as f64);
            }
            cairo_restore(cr);
        }
    }

    /// MintBar başlangıç logosu (yaprak biçimli).
    pub fn mint_logo(&self, r: Rect, c: Color) {
        let cr = self.cr.get();
        if cr.is_null() {
            return;
        }
        let cx = ((r.left + r.right) / 2.0) as f64;
        let cy = ((r.top + r.bottom) / 2.0) as f64;
        let s = (r.width().min(r.height()) * 0.44) as f64;
        unsafe {
            cairo_save(cr);
            // Dış yuvarlak yaprak rozeti
            cairo_new_path(cr);
            cairo_arc(cr, cx, cy, s, 0.0, 2.0 * PI);
            self.set_color(c.alpha(0.18));
            cairo_fill(cr);

            cairo_new_path(cr);
            cairo_set_line_width(cr, (s * 0.17).max(1.4));
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
            self.set_color(c);
            // "LM" / Mint stilize yaprak çizimi
            cairo_move_to(cr, cx - s * 0.48, cy - s * 0.44);
            cairo_line_to(cr, cx - s * 0.48, cy + s * 0.20);
            cairo_arc(cr, cx - s * 0.18, cy + s * 0.20, s * 0.30, PI, PI / 2.0);
            cairo_line_to(cr, cx + s * 0.44, cy + s * 0.50);
            cairo_stroke(cr);

            cairo_new_path(cr);
            cairo_move_to(cr, cx - s * 0.14, cy + s * 0.22);
            cairo_line_to(cr, cx - s * 0.14, cy - s * 0.22);
            cairo_arc(cr, cx + s * 0.04, cy - s * 0.10, s * 0.18, PI, 0.0);
            cairo_line_to(cr, cx + s * 0.22, cy + s * 0.22);
            cairo_move_to(cr, cx + s * 0.22, cy - s * 0.10);
            cairo_arc(cr, cx + s * 0.36, cy - s * 0.10, s * 0.14, PI, 0.0);
            cairo_line_to(cr, cx + s * 0.50, cy + s * 0.22);
            cairo_stroke(cr);
            cairo_restore(cr);
        }
    }

    /// Windows Segoe MDL2 simge kodlarını (ve adlandırılmış simgeleri) saf Cairo vektör olarak çizer.
    fn draw_icon(&self, s: &str, r: Rect, c: Color) -> bool {
        let cr = self.cr.get();
        if cr.is_null() {
            return false;
        }
        let cx = ((r.left + r.right) / 2.0) as f64;
        let cy = ((r.top + r.bottom) / 2.0) as f64;
        let u = (r.width().min(r.height()) * 0.36).clamp(4.0, 12.0) as f64;
        unsafe {
            cairo_save(cr);
            cairo_set_line_width(cr, (u * 0.24).clamp(1.2, 2.0));
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
            self.set_color(c);
            let drawn = match s {
                // Kapat (X)
                "\u{E711}" => {
                    cairo_move_to(cr, cx - u * 0.65, cy - u * 0.65);
                    cairo_line_to(cr, cx + u * 0.65, cy + u * 0.65);
                    cairo_move_to(cr, cx + u * 0.65, cy - u * 0.65);
                    cairo_line_to(cr, cx - u * 0.65, cy + u * 0.65);
                    cairo_stroke(cr);
                    true
                }
                // Onay (✓)
                "\u{E73E}" => {
                    cairo_move_to(cr, cx - u * 0.7, cy + u * 0.05);
                    cairo_line_to(cr, cx - u * 0.15, cy + u * 0.6);
                    cairo_line_to(cr, cx + u * 0.75, cy - u * 0.55);
                    cairo_stroke(cr);
                    true
                }
                // Ses: sessiz, düşük, orta, yüksek
                "\u{E74F}" | "\u{E993}" | "\u{E994}" | "\u{E995}" | "\u{E767}" => {
                    cairo_move_to(cr, cx - u * 0.75, cy - u * 0.28);
                    cairo_line_to(cr, cx - u * 0.35, cy - u * 0.28);
                    cairo_line_to(cr, cx + u * 0.05, cy - u * 0.68);
                    cairo_line_to(cr, cx + u * 0.05, cy + u * 0.68);
                    cairo_line_to(cr, cx - u * 0.35, cy + u * 0.28);
                    cairo_line_to(cr, cx - u * 0.75, cy + u * 0.28);
                    cairo_close_path(cr);
                    cairo_stroke(cr);
                    if s == "\u{E74F}" {
                        cairo_move_to(cr, cx + u * 0.32, cy - u * 0.3);
                        cairo_line_to(cr, cx + u * 0.82, cy + u * 0.3);
                        cairo_move_to(cr, cx + u * 0.82, cy - u * 0.3);
                        cairo_line_to(cr, cx + u * 0.32, cy + u * 0.3);
                        cairo_stroke(cr);
                    } else {
                        let waves = match s {
                            "\u{E993}" => 1,
                            "\u{E994}" => 2,
                            _ => 3,
                        };
                        for i in 1..=waves {
                            let rad = u * (0.28 + i as f64 * 0.22);
                            cairo_new_path(cr);
                            cairo_arc(cr, cx + u * 0.08, cy, rad, -0.7, 0.7);
                            cairo_stroke(cr);
                        }
                    }
                    true
                }
                // Kulaklık
                "\u{E7F6}" => {
                    cairo_arc(cr, cx, cy + u * 0.1, u * 0.72, PI, 0.0);
                    cairo_stroke(cr);
                    cairo_rectangle(cr, cx - u * 0.84, cy + u * 0.05, u * 0.34, u * 0.62);
                    cairo_rectangle(cr, cx + u * 0.50, cy + u * 0.05, u * 0.34, u * 0.62);
                    cairo_fill(cr);
                    true
                }
                // Klavye / Pil
                "\u{E765}" => {
                    cairo_rectangle(cr, cx - u * 0.85, cy - u * 0.5, u * 1.7, u * 1.0);
                    cairo_stroke(cr);
                    for i in -2..=2 {
                        cairo_rectangle(cr, cx + i as f64 * u * 0.28 - u * 0.08, cy - u * 0.22, u * 0.16, u * 0.16);
                    }
                    cairo_rectangle(cr, cx - u * 0.42, cy + u * 0.12, u * 0.84, u * 0.16);
                    cairo_fill(cr);
                    true
                }
                // Pil göstergesi
                "\u{E83F}" => {
                    cairo_rectangle(cr, cx - u * 0.82, cy - u * 0.45, u * 1.45, u * 0.9);
                    cairo_stroke(cr);
                    cairo_rectangle(cr, cx + u * 0.65, cy - u * 0.2, u * 0.2, u * 0.4);
                    cairo_fill(cr);
                    cairo_rectangle(cr, cx - u * 0.62, cy - u * 0.25, u * 0.9, u * 0.5);
                    cairo_fill(cr);
                    true
                }
                // GPU / Sıcaklık (termometre)
                "\u{E9CA}" | "\u{E950}" => {
                    cairo_move_to(cr, cx, cy - u * 0.78);
                    cairo_line_to(cr, cx, cy + u * 0.35);
                    cairo_stroke(cr);
                    cairo_new_path(cr);
                    cairo_arc(cr, cx, cy + u * 0.52, u * 0.34, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    true
                }
                // Şarj şimşeği
                "\u{E945}" => {
                    cairo_move_to(cr, cx + u * 0.15, cy - u * 0.85);
                    cairo_line_to(cr, cx - u * 0.45, cy + u * 0.08);
                    cairo_line_to(cr, cx + u * 0.05, cy + u * 0.08);
                    cairo_line_to(cr, cx - u * 0.15, cy + u * 0.85);
                    cairo_line_to(cr, cx + u * 0.45, cy - u * 0.08);
                    cairo_line_to(cr, cx - u * 0.05, cy - u * 0.08);
                    cairo_close_path(cr);
                    cairo_fill(cr);
                    true
                }
                // Oynat
                "\u{E768}" => {
                    cairo_move_to(cr, cx - u * 0.45, cy - u * 0.68);
                    cairo_line_to(cr, cx + u * 0.68, cy);
                    cairo_line_to(cr, cx - u * 0.45, cy + u * 0.68);
                    cairo_close_path(cr);
                    cairo_fill(cr);
                    true
                }
                // Duraklat
                "\u{E769}" => {
                    cairo_rectangle(cr, cx - u * 0.52, cy - u * 0.62, u * 0.34, u * 1.24);
                    cairo_rectangle(cr, cx + u * 0.18, cy - u * 0.62, u * 0.34, u * 1.24);
                    cairo_fill(cr);
                    true
                }
                // Önceki
                "\u{E892}" => {
                    cairo_rectangle(cr, cx - u * 0.66, cy - u * 0.58, u * 0.22, u * 1.16);
                    cairo_fill(cr);
                    cairo_move_to(cr, cx + u * 0.62, cy - u * 0.58);
                    cairo_line_to(cr, cx - u * 0.32, cy);
                    cairo_line_to(cr, cx + u * 0.62, cy + u * 0.58);
                    cairo_close_path(cr);
                    cairo_fill(cr);
                    true
                }
                // Sonraki
                "\u{E893}" => {
                    cairo_rectangle(cr, cx + u * 0.44, cy - u * 0.58, u * 0.22, u * 1.16);
                    cairo_fill(cr);
                    cairo_move_to(cr, cx - u * 0.62, cy - u * 0.58);
                    cairo_line_to(cr, cx + u * 0.32, cy);
                    cairo_line_to(cr, cx - u * 0.62, cy + u * 0.58);
                    cairo_close_path(cr);
                    cairo_fill(cr);
                    true
                }
                // Arama büyüteci
                "\u{E721}" => {
                    cairo_arc(cr, cx - u * 0.18, cy - u * 0.18, u * 0.52, 0.0, 2.0 * PI);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx + u * 0.2, cy + u * 0.2);
                    cairo_line_to(cr, cx + u * 0.78, cy + u * 0.78);
                    cairo_stroke(cr);
                    true
                }
                // Klasör
                "\u{E8B7}" => {
                    cairo_move_to(cr, cx - u * 0.8, cy - u * 0.55);
                    cairo_line_to(cr, cx - u * 0.2, cy - u * 0.55);
                    cairo_line_to(cr, cx, cy - u * 0.32);
                    cairo_line_to(cr, cx + u * 0.8, cy - u * 0.32);
                    cairo_line_to(cr, cx + u * 0.8, cy + u * 0.6);
                    cairo_line_to(cr, cx - u * 0.8, cy + u * 0.6);
                    cairo_close_path(cr);
                    cairo_stroke(cr);
                    true
                }
                // İndirilenler
                "\u{E896}" => {
                    cairo_move_to(cr, cx, cy - u * 0.72);
                    cairo_line_to(cr, cx, cy + u * 0.32);
                    cairo_move_to(cr, cx - u * 0.45, cy - u * 0.08);
                    cairo_line_to(cr, cx, cy + u * 0.38);
                    cairo_line_to(cr, cx + u * 0.45, cy - u * 0.08);
                    cairo_move_to(cr, cx - u * 0.7, cy + u * 0.7);
                    cairo_line_to(cr, cx + u * 0.7, cy + u * 0.7);
                    cairo_stroke(cr);
                    true
                }
                // Raf / Kutu / Zip
                "\u{E7B8}" => {
                    cairo_rectangle(cr, cx - u * 0.72, cy - u * 0.6, u * 1.44, u * 1.2);
                    cairo_move_to(cr, cx - u * 0.72, cy - u * 0.15);
                    cairo_line_to(cr, cx + u * 0.72, cy - u * 0.15);
                    cairo_stroke(cr);
                    true
                }
                // Güç
                "\u{E7E8}" => {
                    cairo_arc(cr, cx, cy + u * 0.08, u * 0.65, -0.95, PI + 0.95);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx, cy - u * 0.78);
                    cairo_line_to(cr, cx, cy - u * 0.02);
                    cairo_stroke(cr);
                    true
                }
                // Kilit
                "\u{E72E}" => {
                    cairo_arc(cr, cx, cy - u * 0.25, u * 0.38, PI, 0.0);
                    cairo_stroke(cr);
                    cairo_rectangle(cr, cx - u * 0.62, cy - u * 0.15, u * 1.24, u * 0.85);
                    cairo_stroke(cr);
                    true
                }
                // Uyku (ay)
                "\u{E708}" => {
                    cairo_arc(cr, cx + u * 0.08, cy, u * 0.68, 0.4, 2.0 * PI - 0.9);
                    cairo_stroke(cr);
                    true
                }
                // Yeniden başlat
                "\u{E777}" | "\u{E7A7}" => {
                    cairo_arc(cr, cx, cy, u * 0.64, -0.4, 1.5 * PI);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx + u * 0.35, cy - u * 0.72);
                    cairo_line_to(cr, cx + u * 0.65, cy - u * 0.32);
                    cairo_line_to(cr, cx + u * 0.22, cy - u * 0.22);
                    cairo_stroke(cr);
                    true
                }
                // Ayarlar (dişli)
                "\u{E713}" => {
                    cairo_arc(cr, cx, cy, u * 0.36, 0.0, 2.0 * PI);
                    cairo_stroke(cr);
                    for i in 0..8 {
                        let a = i as f64 * PI / 4.0;
                        cairo_move_to(cr, cx + a.cos() * u * 0.56, cy + a.sin() * u * 0.56);
                        cairo_line_to(cr, cx + a.cos() * u * 0.82, cy + a.sin() * u * 0.82);
                    }
                    cairo_stroke(cr);
                    true
                }
                // Palet / Görünüm / Renk
                "\u{E790}" | "\u{E91B}" | "\u{EF3C}" => {
                    cairo_arc(cr, cx, cy, u * 0.68, 0.0, 2.0 * PI);
                    cairo_stroke(cr);
                    cairo_arc(cr, cx - u * 0.22, cy - u * 0.16, u * 0.14, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    cairo_arc(cr, cx + u * 0.22, cy - u * 0.16, u * 0.14, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    cairo_arc(cr, cx, cy + u * 0.24, u * 0.14, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    true
                }
                // Sabitle (pin)
                "\u{E718}" | "\u{E840}" => {
                    cairo_move_to(cr, cx - u * 0.45, cy - u * 0.55);
                    cairo_line_to(cr, cx + u * 0.45, cy - u * 0.55);
                    cairo_line_to(cr, cx + u * 0.28, cy + u * 0.05);
                    cairo_line_to(cr, cx + u * 0.62, cy + u * 0.25);
                    cairo_line_to(cr, cx - u * 0.62, cy + u * 0.25);
                    cairo_line_to(cr, cx - u * 0.28, cy + u * 0.05);
                    cairo_close_path(cr);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx, cy + u * 0.25);
                    cairo_line_to(cr, cx, cy + u * 0.8);
                    cairo_stroke(cr);
                    true
                }
                // Bildirim zili
                "\u{EA8F}" | "\u{EBA0}" => {
                    cairo_arc(cr, cx, cy - u * 0.1, u * 0.52, PI, 0.0);
                    cairo_line_to(cr, cx + u * 0.68, cy + u * 0.48);
                    cairo_line_to(cr, cx - u * 0.68, cy + u * 0.48);
                    cairo_close_path(cr);
                    cairo_stroke(cr);
                    cairo_arc(cr, cx, cy + u * 0.68, u * 0.16, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    true
                }
                // Telefon
                "\u{E8EA}" => {
                    cairo_rectangle(cr, cx - u * 0.46, cy - u * 0.78, u * 0.92, u * 1.56);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx - u * 0.15, cy + u * 0.52);
                    cairo_line_to(cr, cx + u * 0.15, cy + u * 0.52);
                    cairo_stroke(cr);
                    true
                }
                // Çöp kutusu
                "\u{E74D}" => {
                    cairo_move_to(cr, cx - u * 0.72, cy - u * 0.48);
                    cairo_line_to(cr, cx + u * 0.72, cy - u * 0.48);
                    cairo_move_to(cr, cx - u * 0.28, cy - u * 0.72);
                    cairo_line_to(cr, cx + u * 0.28, cy - u * 0.72);
                    cairo_rectangle(cr, cx - u * 0.52, cy - u * 0.48, u * 1.04, u * 1.22);
                    cairo_stroke(cr);
                    true
                }
                // Monitör / Ekran
                "\u{E7F4}" | "\u{E7FC}" => {
                    cairo_rectangle(cr, cx - u * 0.8, cy - u * 0.62, u * 1.6, u * 1.0);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx, cy + u * 0.38);
                    cairo_line_to(cr, cx, cy + u * 0.74);
                    cairo_move_to(cr, cx - u * 0.42, cy + u * 0.74);
                    cairo_line_to(cr, cx + u * 0.42, cy + u * 0.74);
                    cairo_stroke(cr);
                    true
                }
                // Yukarı / Aşağı ok
                "\u{E70E}" => {
                    cairo_move_to(cr, cx - u * 0.55, cy + u * 0.25);
                    cairo_line_to(cr, cx, cy - u * 0.35);
                    cairo_line_to(cr, cx + u * 0.55, cy + u * 0.25);
                    cairo_stroke(cr);
                    true
                }
                "\u{E70D}" => {
                    cairo_move_to(cr, cx - u * 0.55, cy - u * 0.25);
                    cairo_line_to(cr, cx, cy + u * 0.35);
                    cairo_line_to(cr, cx + u * 0.55, cy - u * 0.25);
                    cairo_stroke(cr);
                    true
                }
                // Medya / Belge / Resim / Video / Ses / Kopyala
                "\u{EB9F}" | "\u{EA90}" | "\u{E714}" | "\u{E8B2}" | "\u{E8D6}" | "\u{E740}" | "\u{E8C8}" | "\u{E8A7}" => {
                    cairo_rectangle(cr, cx - u * 0.6, cy - u * 0.72, u * 1.2, u * 1.44);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx - u * 0.32, cy - u * 0.2);
                    cairo_line_to(cr, cx + u * 0.32, cy - u * 0.2);
                    cairo_move_to(cr, cx - u * 0.32, cy + u * 0.2);
                    cairo_line_to(cr, cx + u * 0.2, cy + u * 0.2);
                    cairo_stroke(cr);
                    true
                }
                // Diğer PUA kodları (fallback nokta)
                _ if s.chars().next().is_some_and(|ch| ('\u{E000}'..='\u{F8FF}').contains(&ch)) => {
                    cairo_arc(cr, cx, cy, u * 0.32, 0.0, 2.0 * PI);
                    cairo_fill(cr);
                    true
                }
                _ => false,
            };
            cairo_restore(cr);
            drawn
        }
    }
}

unsafe fn make_pango_layout(cr: *mut cairo_t, text: &str, f: Font, width: f32, height: f32) -> *mut PangoLayout {
    let layout = pango_cairo_create_layout(cr);
    let desc_name = CString::new("Ubuntu, Noto Sans, DejaVu Sans, Sans").unwrap();
    let desc = pango_font_description_from_string(desc_name.as_ptr());
    pango_font_description_set_absolute_size(desc, f.size as c_double * PANGO_SCALE as c_double);
    pango_font_description_set_weight(desc, f.weight);
    pango_layout_set_font_description(layout, desc);
    pango_font_description_free(desc);

    pango_layout_set_alignment(layout, f.align);
    pango_layout_set_width(layout, (width.max(1.0) * PANGO_SCALE as f32) as c_int);
    if f.wrap {
        pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
        if height < 5000.0 {
            pango_layout_set_height(layout, (height.max(1.0) * PANGO_SCALE as f32) as c_int);
            pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
        }
    } else {
        pango_layout_set_single_paragraph_mode(layout, 1);
        pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
    }
    pango_layout_set_text(layout, text.as_ptr() as *const _, text.len() as c_int);
    layout
}

fn measure_text(s: &str, f: Font, width: f32, height: f32) -> Option<(f32, f32)> {
    unsafe {
        let surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
        if surf.is_null() {
            return None;
        }
        let cr = cairo_create(surf);
        let layout = make_pango_layout(cr, s, f, width, height);
        let (mut w, mut h) = (0, 0);
        pango_layout_get_pixel_size(layout, &mut w, &mut h);
        g_object_unref(layout as *mut c_void);
        cairo_destroy(cr);
        cairo_surface_destroy(surf);
        Some((w as f32, h as f32))
    }
}
