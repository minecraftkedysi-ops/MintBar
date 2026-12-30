//! MintBar — Linux Mint (Cinnamon / X11) için yüzen adalar görev çubuğu.
//! Bir şey hareket etmiyorsa çizim yapmaz, uyur.
#![allow(dead_code, non_upper_case_globals)]

mod audio;
mod bar;
mod calc;
mod clip;
mod convert;
mod dock;
mod files;
mod find;
mod gfx;
mod image;
mod index;
mod keys;
mod media;
mod model;
mod motion;
mod notes;
mod office;
mod phone;
mod picker;
mod qr;
mod rates;
mod sensors;
mod shelf;
mod shell;
mod start;
mod sys;
mod theme;
mod toasts;
mod trash;
mod view3d;
mod views;

use dock::Dock;
use files::Files;
use find::Find;
use gfx::*;
use motion::Spring;
use notes::Center;
use phone::Phone;
use picker::Picker;
use sensors::CHARGING;
use shelf::Shelf;
use shell::{Look, Monitor, Pin};
use start::Start;
use std::ffi::{c_char, c_int, c_uchar};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use sys::*;
use theme::*;
use view3d::Model;
use views::*;

const MARGIN: f32 = 8.0;
const GAP: f32 = 8.0;
const EDGE: f32 = 8.0;

const LEFT: usize = 0;
const DOCK: usize = 1;
const MUSIC: usize = 2;
const TOOLS: usize = 3;
const CLOCK: usize = 4;

const CLOCK_W: f32 = 96.0;
const TOOLS_W: f32 = 84.0;
const MUSIC_W: f32 = 248.0;
const LOW_BAT: i32 = 15;

// Arka plan uyandırma mesaj kodları
const MSG_SENSORS: u32 = 2000;
const MSG_START: u32 = 2001;
const MSG_MEDIA: u32 = 2002;
const MSG_FIND: u32 = 2003;
const MSG_FILES: u32 = 2004;
const MSG_SHELF: u32 = 2005;
const MSG_CONVERT: u32 = 2006;
const MSG_PHONE: u32 = 2007;
const MSG_TRASH: u32 = 2008;
const MSG_MODEL: u32 = 2009;

static QUIT_SIGNAL: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: c_int) {
    QUIT_SIGNAL.store(true, Relaxed);
}

extern "C" {
    fn signal(sig: c_int, handler: extern "C" fn(c_int)) -> usize;
}

// ---- Saydam X11 penceresi ----

struct XWin {
    win: Window,
    surf: Option<Surface>,
    pos: Point,
    shown: bool,
    dirty: bool,
}

impl XWin {
    fn new(dpy: *mut Display, root: Window, vinfo: &XVisualInfo, cmap: Colormap, input_keys: bool) -> XWin {
        let mut mask = ExposureMask
            | ButtonPressMask
            | ButtonReleaseMask
            | PointerMotionMask
            | EnterWindowMask
            | LeaveWindowMask
            | StructureNotifyMask;
        if input_keys {
            mask |= KeyPressMask | FocusChangeMask;
        }
        let mut attr: XSetWindowAttributes = unsafe { std::mem::zeroed() };
        attr.colormap = cmap;
        attr.background_pixel = 0;
        attr.border_pixel = 0;
        attr.override_redirect = 1;
        attr.event_mask = mask;
        let flags = CWColormap | CWBackPixel | CWBorderPixel | CWOverrideRedirect | CWEventMask;
        let win = unsafe {
            XCreateWindow(
                dpy,
                root,
                -2000,
                -2000,
                10,
                10,
                0,
                vinfo.depth,
                InputOutput,
                vinfo.visual,
                flags,
                &mut attr,
            )
        };
        set_dock_hints(dpy, win);
        XWin { win, surf: None, pos: Point { x: -2000, y: -2000 }, shown: false, dirty: true }
    }

    fn fit(&mut self, w: i32, h: i32) {
        let (w, h) = (w.max(1), h.max(1));
        if self.surf.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.surf = Surface::new(w, h);
            self.dirty = true;
        }
    }

    fn show(&mut self, dpy: *mut Display) {
        if !self.shown {
            unsafe {
                XMapRaised(dpy, self.win);
            }
            self.shown = true;
        }
    }

    fn hide(&mut self, dpy: *mut Display) {
        if self.shown {
            unsafe {
                XUnmapWindow(dpy, self.win);
            }
            self.shown = false;
        }
    }

    fn destroy(&self, dpy: *mut Display) {
        unsafe {
            XDestroyWindow(dpy, self.win);
        }
    }
}

fn set_dock_hints(dpy: *mut Display, win: Window) {
    unsafe {
        let wtype = intern(dpy, "_NET_WM_WINDOW_TYPE");
        let dock = intern(dpy, "_NET_WM_WINDOW_TYPE_DOCK");
        XChangeProperty(dpy, win, wtype, XA_ATOM, 32, PropModeReplace, &dock as *const Atom as *const c_uchar, 1);

        let state = intern(dpy, "_NET_WM_STATE");
        let states = [
            intern(dpy, "_NET_WM_STATE_ABOVE"),
            intern(dpy, "_NET_WM_STATE_STICKY"),
            intern(dpy, "_NET_WM_STATE_SKIP_TASKBAR"),
            intern(dpy, "_NET_WM_STATE_SKIP_PAGER"),
        ];
        XChangeProperty(
            dpy,
            win,
            state,
            XA_ATOM,
            32,
            PropModeReplace,
            states.as_ptr() as *const c_uchar,
            states.len() as c_int,
        );

        let pid = std::process::id() as u64;
        let pid_atom = intern(dpy, "_NET_WM_PID");
        XChangeProperty(dpy, win, pid_atom, XA_CARDINAL, 32, PropModeReplace, &pid as *const u64 as *const c_uchar, 1);
    }
}

// ---- Her monitördeki adalar ----

struct ScreenBar {
    mon: Monitor,
    wins: [XWin; 5], // LEFT, DOCK, MUSIC, TOOLS, CLOCK
    glows: [Spring; 5],
    dock: Dock,
    music_hover: Option<usize>, // 0: prev, 1: play/pause, 2: next
    tools_hover: Option<usize>, // 0: indirilenler, 1: raf
    hide_y: Spring,
    hidden: bool,
}

impl ScreenBar {
    fn new(dpy: *mut Display, root: Window, vinfo: &XVisualInfo, cmap: Colormap, mon: Monitor, g: &Gfx, pins: &[Pin], look: &Look) -> ScreenBar {
        let wins = std::array::from_fn(|_| XWin::new(dpy, root, vinfo, cmap, false));
        let glows = std::array::from_fn(|_| Spring::new(0.0, 420.0, 0.0));
        let mut dock = Dock::new(g, pins.to_vec());
        dock.set_look(look);
        ScreenBar {
            mon,
            wins,
            glows,
            dock,
            music_hover: None,
            tools_hover: None,
            hide_y: Spring::new(0.0, 320.0, 0.0),
            hidden: false,
        }
    }

    fn scale(&self, look: &Look) -> f32 {
        self.mon.scale * look.size
    }

    fn destroy(&self, dpy: *mut Display) {
        for w in &self.wins {
            w.destroy(dpy);
        }
    }

    fn own_windows(&self) -> [Window; 5] {
        self.wins.each_ref().map(|w| w.win)
    }

    fn mark_all_dirty(&mut self) {
        for w in &mut self.wins {
            w.dirty = true;
        }
    }
}

// ---- Açık açılır panel ----

enum PanelKind {
    Menu(List),
    Start,
    Find,
    Center,
    Files,
    Shelf,
    Phone,
    Model,
}

enum Anchor {
    Left(usize),
    Center(usize),
    Right(usize),
    At(usize, i32),
}

struct ActivePanel {
    kind: PanelKind,
    anchor: Anchor,
    win: XWin,
    rise: Spring,
    look_mode: bool,
    mixer_apps: Vec<audio::AppSound>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "MintBar — Linux Mint için yüzen adalar görev çubuğu\n\nKullanım:\n  mintbar             MintBar'ı başlatır ve Cinnamon panelini geçici gizler\n  mintbar --geri      Cinnamon panelini geri getirir\n  mintbar --panel-tut Cinnamon paneline dokunmadan MintBar'ı başlatır\n"
        );
        return;
    }
    if args.iter().any(|a| a == "--geri") {
        bar::restore();
        println!("Cinnamon paneli geri getirildi.");
        return;
    }
    if args.get(1).map(String::as_str) == Some("--bekci") {
        let pid: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
        let tries: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
        bar::guard(pid, tries);
        return;
    }
    if args.get(1).map(String::as_str) == Some("--3mf") {
        if let Some(p) = args.get(2) {
            model::print(p);
        }
        return;
    }

    let keep_panel = args.iter().any(|a| a == "--panel-tut");

    unsafe {
        XInitThreads();
        XSetErrorHandler(Some(ignore_x_error));
        signal(2, on_signal);  // SIGINT
        signal(15, on_signal); // SIGTERM
    }

    let dpy = unsafe { XOpenDisplay(std::ptr::null()) };
    if dpy.is_null() {
        eprintln!("MintBar: X11 ekranına bağlanılamadı (DISPLAY ayarlı değil veya X11 oturumu yok).");
        std::process::exit(1);
    }

    let screen = unsafe { XDefaultScreen(dpy) };
    let root = unsafe { XRootWindow(dpy, screen) };
    let mut vinfo: XVisualInfo = unsafe { std::mem::zeroed() };
    if unsafe { XMatchVisualInfo(dpy, screen, 32, TrueColor, &mut vinfo) } == 0 {
        eprintln!("MintBar: 32-bit ARGB saydam görsel bulunamadı (compositor etkin olmalı).");
        unsafe { XCloseDisplay(dpy) };
        std::process::exit(1);
    }
    let cmap = unsafe { XCreateColormap(dpy, root, vinfo.visual, AllocNone) };
    unsafe {
        XSelectInput(dpy, root, PropertyChangeMask | KeyPressMask | SubstructureNotifyMask);
    }

    let wake_fd = sys::init_wake();
    let x11_fd = unsafe { XConnectionNumber(dpy) };
    let hotkeys = keys::Hotkeys::grab(dpy, root);

    if !keep_panel {
        bar::hide_cinnamon_panel();
        bar::start_guard(0);
    }

    let mut look = Look::load();
    theme::apply(&look);
    let mut g = Gfx::new(1.0);
    let mut pins = shell::pins();

    let mons = shell::monitors(dpy, root);
    let mut bars: Vec<ScreenBar> = mons
        .iter()
        .cloned()
        .map(|m| ScreenBar::new(dpy, root, &vinfo, cmap, m, &g, &pins, &look))
        .collect();

    // Arka plan servisleri
    sensors::start(MSG_SENSORS);
    clip::listen();
    let media_tx = media::start(MSG_MEDIA);
    let trash_tx = trash::start(MSG_TRASH);

    let mut start_view = Start::new(MSG_START);
    let mut find_view = Find::new(MSG_FIND);
    let mut center_view = Center::new();
    let mut files_view = Files::new(MSG_FILES);
    let mut shelf_view = Shelf::new(MSG_SHELF);
    let mut phone_view = Phone::new();
    let mut model_view = Model::default();

    let mut panel: Option<ActivePanel> = None;
    let mut bubble: Option<(Bubble, XWin, Instant, usize)> = None;
    let mut picker_state: Option<Picker> = None;
    let picker_win = XWin::new(dpy, root, &vinfo, cmap, false);

    let mut cached_art: Option<(String, Bitmap)> = None;
    let mut cached_vol = audio::volume();
    let mut last_clock_min = 99u32;
    let mut last_poll = Instant::now() - Duration::from_secs(10);
    let mut last_frame = Instant::now();
    let mut dragging_dock: Option<usize> = None;
    let mut dragging_panel = false;

    // İlk pencere senkronizasyonu ve çizim
    sync_windows(dpy, root, &g, &mut bars);
    paint_all_bars(dpy, &mut g, &mut bars, &look, cached_vol, shelf_view.count(), &mut cached_art);

    // Ana olay döngüsü (boşta 0% CPU)
    while !QUIT_SIGNAL.load(Relaxed) {
        // 1. X11 olaylarını tüket
        while unsafe { XPending(dpy) } > 0 {
            let mut ev: XEvent = unsafe { std::mem::zeroed() };
            unsafe { XNextEvent(dpy, &mut ev) };
            let etype = unsafe { ev.type_ };

            if etype == SelectionRequest {
                clip::handle_selection_request(dpy, unsafe { &ev.selection_request });
                continue;
            }

            // Renk seçici etkinse fare/klavye ona gider
            if let Some(pk) = &mut picker_state {
                match etype {
                    MotionNotify => {
                        let m = unsafe { ev.motion };
                        pk.moved(Point { x: m.x_root, y: m.y_root });
                    }
                    ButtonPress => {
                        let b = unsafe { ev.button };
                        if b.button == 1 {
                            let c = pk.color();
                            picker::remember(c);
                            let h = picker::hex(c);
                            if let Some(bar) = bars.first() {
                                clip::copy(dpy, bar.wins[LEFT].win, &h);
                            }
                            let _ = toasts::push("Renk Seçici", &h, &format!("{}  ·  {}", picker::rgb(c), picker::hsl(c)));
                            show_bubble_text(dpy, &vinfo, cmap, root, &mut bubble, format!("{h} panoya kopyalandı"), 0);
                            picker_state = None;
                        } else if b.button == 3 {
                            picker_state = None;
                        } else if b.button == 4 {
                            pk.zoom(1.0);
                        } else if b.button == 5 {
                            pk.zoom(-1.0);
                        }
                    }
                    KeyPress => {
                        picker_state = None;
                    }
                    _ => {}
                }
                continue;
            }

            match etype {
                KeyPress => {
                    let mut kev = unsafe { ev.key };
                    if kev.window == root {
                        if let Some(hk) = hotkeys.match_key(&kev) {
                            let mon_idx = cursor_monitor(dpy, root, &bars);
                            match hk {
                                keys::FIND => {
                                    let apps = start_view.search_hits("", 0);
                                    find_view.open(String::new(), apps, &g, MSG_FIND);
                                    open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Find, Anchor::Center(mon_idx), true);
                                }
                                keys::START => {
                                    start_view.open();
                                    open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Start, Anchor::Center(mon_idx), true);
                                }
                                keys::PICK => {
                                    close_panel(dpy, &mut panel);
                                    let mons: Vec<Monitor> = bars.iter().map(|b| b.mon.clone()).collect();
                                    picker_state = Picker::new(dpy, root, picker_win.win, &mons);
                                }
                                _ => {}
                            }
                        }
                    } else if let Some(p) = &mut panel {
                        if kev.window == p.win.win {
                            let mut buf = [0 as c_char; 32];
                            let mut ksym: KeySym = 0;
                            let n = unsafe { XLookupString(&mut kev, buf.as_mut_ptr(), buf.len() as i32, &mut ksym, std::ptr::null_mut()) };
                            if ksym == XK_Escape {
                                close_panel(dpy, &mut panel);
                            } else if ksym == XK_Return || ksym == XK_KP_Enter {
                                let act = match p.kind {
                                    PanelKind::Start => start_view.enter(),
                                    PanelKind::Find => find_view.enter(),
                                    _ => None,
                                };
                                if let Some(act) = act {
                                    run_act(
                                        act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                        &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                        &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                        &mut shelf_view, &mut phone_view, &mut model_view,
                                        &media_tx, &trash_tx, &mut cached_vol,
                                    );
                                }
                            } else if ksym == XK_BackSpace {
                                let changed = match p.kind {
                                    PanelKind::Start => start_view.backspace(),
                                    PanelKind::Find => {
                                        let next_q = {
                                            let mut s = find_view.query.clone();
                                            s.pop();
                                            s
                                        };
                                        let hits = start_view.search_hits(&next_q, 4);
                                        find_view.backspace(hits, &g)
                                    }
                                    _ => false,
                                };
                                if changed {
                                    p.win.dirty = true;
                                }
                            } else if ksym == XK_Up || ksym == XK_Down || ksym == XK_Left || ksym == XK_Right {
                                let changed = match p.kind {
                                    PanelKind::Start => {
                                        let d = match ksym {
                                            XK_Up => -6,
                                            XK_Down => 6,
                                            XK_Left => -1,
                                            _ => 1,
                                        };
                                        start_view.move_sel(d)
                                    }
                                    PanelKind::Find => find_view.move_sel(if ksym == XK_Up { -1 } else { 1 }),
                                    _ => false,
                                };
                                if changed {
                                    p.win.dirty = true;
                                }
                            } else if n > 0 {
                                let bytes: Vec<u8> = buf[..n as usize].iter().map(|&c| c as u8).collect();
                                if let Ok(s) = std::str::from_utf8(&bytes) {
                                    for ch in s.chars() {
                                        if ch.is_control() {
                                            continue;
                                        }
                                        let changed = match p.kind {
                                            PanelKind::Start => start_view.type_char(ch),
                                            PanelKind::Find => {
                                                let mut next_q = find_view.query.clone();
                                                next_q.push(ch);
                                                let hits = start_view.search_hits(&next_q, 4);
                                                find_view.type_char(ch, hits, &g)
                                            }
                                            _ => false,
                                        };
                                        if changed {
                                            p.win.dirty = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                PropertyNotify => {
                    let pev = unsafe { ev.property };
                    if pev.window == root {
                        let cl = intern(dpy, "_NET_CLIENT_LIST_STACKING");
                        let act = intern(dpy, "_NET_ACTIVE_WINDOW");
                        if pev.atom == cl || pev.atom == act {
                            sync_windows(dpy, root, &g, &mut bars);
                        }
                    }
                }
                MotionNotify => {
                    let m = unsafe { ev.motion };
                    if let Some(p) = &mut panel {
                        if m.window == p.win.win {
                            let scale = bar_scale(&bars, &p.anchor, &look);
                            let lx = m.x as f32 / scale - EDGE;
                            let ly = m.y as f32 / scale - EDGE;
                            if dragging_panel {
                                if let Some(act) = view_drag(&mut p.kind, lx, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                    run_act(
                                        act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                        &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                        &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                        &mut shelf_view, &mut phone_view, &mut model_view,
                                        &media_tx, &trash_tx, &mut cached_vol,
                                    );
                                }
                            } else if view_moved(&mut p.kind, lx, ly, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                p.win.dirty = true;
                            }
                            continue;
                        }
                    }
                    if let Some((bi, wi)) = find_bar_win(&bars, m.window) {
                        let scale = bars[bi].scale(&look);
                        let lx = m.x as f32 / scale;
                        let ly = m.y as f32 / scale;
                        bars[bi].glows[wi].to = 1.0;
                        match wi {
                            DOCK => {
                                let center_x = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                                if dragging_dock == Some(bi) {
                                    bars[bi].dock.drag(center_x);
                                } else {
                                    bars[bi].dock.hover(&g, center_x);
                                }
                                bars[bi].wins[DOCK].dirty = true;
                            }
                            MUSIC => {
                                let old = bars[bi].music_hover;
                                let hit = music_button_at(lx - EDGE, ly - EDGE, look.height);
                                if old != hit {
                                    bars[bi].music_hover = hit;
                                    bars[bi].wins[MUSIC].dirty = true;
                                }
                            }
                            TOOLS => {
                                let old = bars[bi].tools_hover;
                                let hit = tools_button_at(lx - EDGE);
                                if old != hit {
                                    bars[bi].tools_hover = hit;
                                    bars[bi].wins[TOOLS].dirty = true;
                                }
                            }
                            _ => bars[bi].wins[wi].dirty = true,
                        }
                    }
                }
                LeaveNotify => {
                    let lev = unsafe { ev.crossing };
                    if let Some(p) = &mut panel {
                        if lev.window == p.win.win {
                            if view_left(&mut p.kind, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                p.win.dirty = true;
                            }
                            continue;
                        }
                    }
                    if let Some((bi, wi)) = find_bar_win(&bars, lev.window) {
                        bars[bi].glows[wi].to = 0.0;
                        if wi == DOCK {
                            bars[bi].dock.leave();
                        } else if wi == MUSIC {
                            bars[bi].music_hover = None;
                        } else if wi == TOOLS {
                            bars[bi].tools_hover = None;
                        }
                        bars[bi].wins[wi].dirty = true;
                    }
                }
                ButtonPress => {
                    let b = unsafe { ev.button };
                    // Açılır panel içi tıklama / tekerlek
                    if let Some(p) = &mut panel {
                        if b.window == p.win.win {
                            let scale = bar_scale(&bars, &p.anchor, &look);
                            let lx = b.x as f32 / scale - EDGE;
                            let ly = b.y as f32 / scale - EDGE;
                            match b.button {
                                1 => {
                                    dragging_panel = true;
                                    if let Some(act) = view_down(&mut p.kind, lx, ly, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                        run_act(
                                            act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                            &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                            &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                            &mut shelf_view, &mut phone_view, &mut model_view,
                                            &media_tx, &trash_tx, &mut cached_vol,
                                        );
                                    }
                                }
                                3 => {
                                    if let Some(act) = view_right(&mut p.kind, lx, ly, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                        run_act(
                                            act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                            &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                            &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                            &mut shelf_view, &mut phone_view, &mut model_view,
                                            &media_tx, &trash_tx, &mut cached_vol,
                                        );
                                    }
                                }
                                4 | 5 => {
                                    let n = if b.button == 4 { 1.0 } else { -1.0 };
                                    if view_wheel(&mut p.kind, ly, n, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                        p.win.dirty = true;
                                    }
                                }
                                _ => {}
                            }
                            continue;
                        }
                    }

                    // Adalara tıklama
                    if let Some((bi, wi)) = find_bar_win(&bars, b.window) {
                        let scale = bars[bi].scale(&look);
                        let lx = b.x as f32 / scale;
                        let ly = b.y as f32 / scale;
                        let ctrl = (b.state & ControlMask) != 0;

                        if b.button == 4 || b.button == 5 {
                            let notch = if b.button == 4 { 1.0 } else { -1.0 };
                            if ctrl {
                                look.size = (look.size + notch * 0.05).clamp(0.7, 1.35);
                                look.save();
                                for bar in &mut bars {
                                    bar.mark_all_dirty();
                                }
                                show_bubble_text(dpy, &vinfo, cmap, root, &mut bubble, format!("Boyut %{:.0}", look.size * 100.0), bi);
                            } else if wi == DOCK {
                                let cx = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                                if let Some(it) = bars[bi].dock.item_at(cx) {
                                    let key = it.key.clone();
                                    let name = it.name.clone();
                                    let mut apps = audio::apps();
                                    if let Some(a) = apps.iter_mut().find(|a| a.key.contains(&key) || key.contains(&a.key)) {
                                        a.set(a.level + notch * 0.05);
                                        show_bubble_vol(dpy, &vinfo, cmap, root, &mut bubble, a.level, Some(name), bi);
                                        continue;
                                    }
                                }
                                cached_vol = (cached_vol + notch * 0.04).clamp(0.0, 1.0);
                                audio::set_volume(cached_vol);
                                show_bubble_vol(dpy, &vinfo, cmap, root, &mut bubble, cached_vol, None, bi);
                                for bar in &mut bars {
                                    bar.wins[LEFT].dirty = true;
                                }
                            } else {
                                cached_vol = (cached_vol + notch * 0.04).clamp(0.0, 1.0);
                                audio::set_volume(cached_vol);
                                show_bubble_vol(dpy, &vinfo, cmap, root, &mut bubble, cached_vol, None, bi);
                                for bar in &mut bars {
                                    bar.wins[LEFT].dirty = true;
                                }
                            }
                            continue;
                        }

                        if b.button == 2 && wi == DOCK {
                            let cx = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                            if let Some(it) = bars[bi].dock.item_at(cx) {
                                let key = it.key.clone();
                                let name = it.name.clone();
                                let mut apps = audio::apps();
                                if let Some(a) = apps.iter_mut().find(|a| a.key.contains(&key) || key.contains(&a.key)) {
                                    a.mute();
                                    show_bubble_vol(dpy, &vinfo, cmap, root, &mut bubble, a.level, Some(name), bi);
                                }
                            }
                            continue;
                        }

                        if b.button == 1 {
                            match wi {
                                LEFT => {
                                    if matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Menu(_))) {
                                        close_panel(dpy, &mut panel);
                                    } else {
                                        cached_vol = audio::volume();
                                        let list = build_audio_menu(cached_vol);
                                        open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Menu(list), Anchor::Left(bi), false);
                                    }
                                }
                                DOCK => {
                                    let cx = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                                    bars[bi].dock.down(cx);
                                    dragging_dock = Some(bi);
                                    bars[bi].wins[DOCK].dirty = true;
                                }
                                MUSIC => match music_button_at(lx - EDGE, ly - EDGE, look.height) {
                                    Some(0) => {
                                        let _ = media_tx.send(media::Ask::Previous);
                                    }
                                    Some(1) => {
                                        let _ = media_tx.send(media::Ask::Toggle);
                                    }
                                    Some(2) => {
                                        let _ = media_tx.send(media::Ask::Next);
                                    }
                                    _ => {
                                        let _ = media_tx.send(media::Ask::Toggle);
                                    }
                                },
                                TOOLS => match tools_button_at(lx - EDGE) {
                                    Some(0) => {
                                        if matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Files)) {
                                            close_panel(dpy, &mut panel);
                                        } else {
                                            files_view.refresh();
                                            open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Files, Anchor::Right(bi), false);
                                        }
                                    }
                                    Some(1) => {
                                        if matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Shelf)) {
                                            close_panel(dpy, &mut panel);
                                        } else {
                                            open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Shelf, Anchor::Right(bi), false);
                                        }
                                    }
                                    _ => {}
                                },
                                CLOCK => {
                                    if matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Center)) {
                                        close_panel(dpy, &mut panel);
                                    } else {
                                        center_view.open();
                                        open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Center, Anchor::Right(bi), false);
                                    }
                                }
                                _ => {}
                            }
                        } else if b.button == 3 {
                            match wi {
                                DOCK => {
                                    let cx = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                                    if let Some(idx) = bars[bi].dock.at(cx) {
                                        let anchor_x = b.x_root;
                                        if idx == 0 {
                                            let list = build_mintbar_menu(&look);
                                            open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Menu(list), Anchor::At(bi, anchor_x), false);
                                        } else if let Some(it) = bars[bi].dock.items.get(idx) {
                                            let list = build_dock_item_menu(it, bars.len() > 1);
                                            open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Menu(list), Anchor::At(bi, anchor_x), false);
                                        }
                                    }
                                }
                                MUSIC => {
                                    let srcs = media::SOURCES.lock().unwrap().clone();
                                    if !srcs.is_empty() {
                                        let mut rows = vec![Row::Caption("Medya kaynakları".into())];
                                        for (i, s) in srcs.iter().enumerate() {
                                            rows.push(Row::Item {
                                                glyph: if s.playing { "\u{E768}" } else { "\u{E769}" },
                                                text: if s.title.is_empty() { s.app.clone() } else { s.title.clone() },
                                                note: s.app.clone(),
                                                on: s.shown,
                                                act: Act::Source(i),
                                            });
                                        }
                                        let list = List::new(280.0, rows, cached_vol);
                                        open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Menu(list), Anchor::Right(bi), false);
                                    }
                                }
                                _ => {
                                    let list = build_mintbar_menu(&look);
                                    open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Menu(list), Anchor::At(bi, b.x_root), false);
                                }
                            }
                        }
                    } else if panel.is_some() {
                        close_panel(dpy, &mut panel);
                    }
                }
                ButtonRelease => {
                    let b = unsafe { ev.button };
                    if b.button == 1 && dragging_panel {
                        dragging_panel = false;
                        if let Some(p) = &mut panel {
                            if b.window == p.win.win {
                                let scale = bar_scale(&bars, &p.anchor, &look);
                                let lx = b.x as f32 / scale - EDGE;
                                let ly = b.y as f32 / scale - EDGE;
                                if let Some(act) = view_click(&mut p.kind, lx, ly, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view) {
                                    run_act(
                                        act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                        &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                        &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                        &mut shelf_view, &mut phone_view, &mut model_view,
                                        &media_tx, &trash_tx, &mut cached_vol,
                                    );
                                } else {
                                    p.win.dirty = true;
                                }
                            }
                        }
                    }
                    if b.button == 1 {
                        if let Some(bi) = dragging_dock.take() {
                            let scale = bars[bi].scale(&look);
                            let lx = b.x as f32 / scale;
                            let cx = lx - (bars[bi].wins[DOCK].surf.as_ref().map_or(0, |s| s.w) as f32 / scale) / 2.0;
                            if bars[bi].dock.drop() {
                                pins = bars[bi].dock.pinned_list();
                                shell::save_pins(&pins);
                                for bar in &mut bars {
                                    bar.dock.set_pins(&g, &pins);
                                    bar.wins[DOCK].dirty = true;
                                }
                            } else if let Some(act) = bars[bi].dock.click(dpy, cx) {
                                if matches!(act, Act::Start) {
                                    if matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Start)) {
                                        close_panel(dpy, &mut panel);
                                    } else {
                                        start_view.open();
                                        open_panel(dpy, root, &vinfo, cmap, &mut panel, PanelKind::Start, Anchor::Center(bi), true);
                                    }
                                } else {
                                    run_act(
                                        act, dpy, root, &vinfo, cmap, &mut g, &mut bars, &mut look, &mut pins,
                                        &mut panel, &mut bubble, &mut picker_state, &picker_win,
                                        &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                                        &mut shelf_view, &mut phone_view, &mut model_view,
                                        &media_tx, &trash_tx, &mut cached_vol,
                                    );
                                }
                            }
                        }
                    }
                }
                FocusOut => {
                    // Başlat veya Arama dışına tıklandıysa kapat
                    if let Some(p) = &panel {
                        let fev = unsafe { ev.any };
                        if fev.window == p.win.win && matches!(p.kind, PanelKind::Start | PanelKind::Find) {
                            close_panel(dpy, &mut panel);
                        }
                    }
                }
                Expose => {
                    let any = unsafe { ev.any };
                    if let Some((bi, wi)) = find_bar_win(&bars, any.window) {
                        bars[bi].wins[wi].dirty = true;
                    }
                    if let Some(p) = &mut panel {
                        if p.win.win == any.window {
                            p.win.dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }

        // 2. Arka plan bildirimlerini işle
        for (msg, _) in sys::drain_notifications() {
            match msg {
                MSG_SENSORS => {
                    for b in &mut bars {
                        b.wins[LEFT].dirty = true;
                    }
                }
                MSG_START => {
                    if start_view.receive(&g) {
                        if let Some(p) = &mut panel {
                            if matches!(p.kind, PanelKind::Start) {
                                p.win.dirty = true;
                            }
                        }
                    }
                }
                MSG_MEDIA => {
                    for b in &mut bars {
                        b.wins[MUSIC].dirty = true;
                    }
                }
                MSG_FIND => {
                    if find_view.receive() {
                        if let Some(p) = &mut panel {
                            if matches!(p.kind, PanelKind::Find) {
                                p.win.dirty = true;
                            }
                        }
                    }
                }
                MSG_FILES => {
                    if files_view.receive(&g) {
                        if let Some(p) = &mut panel {
                            if matches!(p.kind, PanelKind::Files) {
                                p.win.dirty = true;
                            }
                        }
                    }
                }
                MSG_SHELF => {
                    if shelf_view.receive(&g) {
                        for b in &mut bars {
                            b.wins[TOOLS].dirty = true;
                        }
                        if let Some(p) = &mut panel {
                            if matches!(p.kind, PanelKind::Shelf) {
                                p.win.dirty = true;
                            }
                        }
                    }
                }
                MSG_CONVERT => {
                    let st = convert::state();
                    if st.done {
                        shelf_view.work = None;
                        let msg_txt = if st.fails.is_empty() {
                            format!("{} dosya dönüştürüldü", st.made.len())
                        } else {
                            format!("{} tamam, {} hata", st.made.len(), st.fails.len())
                        };
                        let _ = toasts::push("Dönüştürücü", "İşlem tamamlandı", &msg_txt);
                        show_bubble_text(dpy, &vinfo, cmap, root, &mut bubble, msg_txt, 0);
                    }
                }
                MSG_PHONE => {
                    let fresh = phone_view.receive();
                    if !fresh.is_empty() {
                        files_view.refresh();
                        let _ = toasts::push("Telefon Aktarımı", "Yeni dosya geldi", &format!("{} dosya İndirilenler'e kaydedildi", fresh.len()));
                    }
                    if let Some(p) = &mut panel {
                        if matches!(p.kind, PanelKind::Phone) {
                            p.win.dirty = true;
                        }
                    }
                }
                MSG_TRASH => {
                    let done = std::mem::take(&mut *trash::DONE.lock().unwrap());
                    for d in done {
                        let txt = match d {
                            trash::Done::Deleted(n) => format!("{n} çöp kutusuna taşındı"),
                            trash::Done::Restored(n) => format!("{n} geri getirildi"),
                            trash::Done::Failed(e) => e,
                        };
                        show_bubble_text(dpy, &vinfo, cmap, root, &mut bubble, txt, 0);
                    }
                    files_view.refresh();
                    if let Some(p) = &mut panel {
                        if matches!(p.kind, PanelKind::Files) {
                            p.win.dirty = true;
                        }
                    }
                }
                MSG_MODEL => {
                    model_view.receive();
                    if let Some(p) = &mut panel {
                        if matches!(p.kind, PanelKind::Model) {
                            p.win.dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }

        // 3. Periyodik güncelleme (500ms)
        if last_poll.elapsed() >= Duration::from_millis(500) {
            last_poll = Instant::now();
            sync_windows(dpy, root, &g, &mut bars);
            let t = local_time();
            if t.minute != last_clock_min {
                last_clock_min = t.minute;
                for b in &mut bars {
                    b.wins[CLOCK].dirty = true;
                }
            }
            if let Some(p) = &mut panel {
                if matches!(p.kind, PanelKind::Center) && center_view.calendar.tick() {
                    p.win.dirty = true;
                }
            }
            phone_view.rest(matches!(panel.as_ref().map(|p| &p.kind), Some(PanelKind::Phone)));

            // Akıllı gizlenme
            if look.smart && panel.is_none() {
                let cur = shell::cursor_pos(dpy, root);
                let active = shell::active_window(dpy, root);
                let active_rect = (active != 0).then(|| shell::window_rect(dpy, root, active)).flatten();
                for b in &mut bars {
                    let near_bottom = b.mon.area.contains(cur) && cur.y >= b.mon.area.bottom - 14;
                    let overlaps = active_rect.is_some_and(|r| {
                        r.right > b.mon.area.left + 20
                            && r.left < b.mon.area.right - 20
                            && r.bottom > b.mon.area.bottom - ((look.height + MARGIN * 2.0) * b.scale(&look)) as i32
                    });
                    let want_hide = overlaps && !near_bottom;
                    if b.hidden != want_hide {
                        b.hidden = want_hide;
                        b.hide_y.to = if want_hide { look.height + MARGIN * 2.5 } else { 0.0 };
                    }
                }
            } else {
                for b in &mut bars {
                    if b.hidden {
                        b.hidden = false;
                        b.hide_y.to = 0.0;
                    }
                }
            }

            if let Some((_, bwin, since, _)) = &bubble {
                if since.elapsed() > Duration::from_millis(1600) {
                    bwin.destroy(dpy);
                    bubble = None;
                }
            }
        }

        // 4. Animasyon adımı ve çizim
        let dt = last_frame.elapsed().as_secs_f32().clamp(0.001, 0.05);
        last_frame = Instant::now();
        let mut moving = false;

        for b in &mut bars {
            for (wi, gl) in b.glows.iter_mut().enumerate() {
                gl.step(dt);
                if gl.moving() {
                    moving = true;
                    b.wins[wi].dirty = true;
                }
            }
            if b.dock.step(dt) {
                moving = true;
                b.wins[DOCK].dirty = true;
            }
            b.hide_y.step(dt);
            if b.hide_y.moving() {
                moving = true;
                b.mark_all_dirty();
            }
        }

        paint_all_bars(dpy, &mut g, &mut bars, &look, cached_vol, shelf_view.count(), &mut cached_art);

        if let Some(p) = &mut panel {
            p.rise.step(dt);
            let view_moving = view_step(&mut p.kind, dt, &mut start_view, &mut find_view, &mut center_view, &mut files_view, &mut shelf_view, &mut phone_view, &mut model_view);
            if p.rise.moving() || view_moving {
                moving = true;
                p.win.dirty = true;
            }
            if p.win.dirty {
                paint_panel(
                    dpy, &mut g, p, &bars, &look,
                    &mut start_view, &mut find_view, &mut center_view, &mut files_view,
                    &mut shelf_view, &mut phone_view, &mut model_view,
                );
            }
        }

        if let Some((bub, bwin, _, bi)) = &mut bubble {
            if bub.step(dt) {
                moving = true;
                bwin.dirty = true;
            }
            if bwin.dirty {
                let bar = &bars[(*bi).min(bars.len() - 1)];
                let scale = bar.scale(&look);
                g.scale = scale;
                let (vw, vh) = bub.size();
                let pw = ((vw + EDGE * 2.0) * scale).ceil() as i32;
                let ph = ((vh + EDGE * 2.0) * scale).ceil() as i32;
                bwin.fit(pw, ph);
                bwin.show(dpy);
                if let Some(s) = &bwin.surf {
                    g.draw(s, |g| {
                        g.shift(EDGE, EDGE);
                        bub.paint(g);
                    });
                    let x = bar.mon.area.left + (bar.mon.area.width() - pw) / 2;
                    let y = bar.mon.area.bottom - ((look.height + MARGIN + GAP + 20.0) * scale) as i32 - ph;
                    g.push(dpy, bwin.win, s, Point { x, y }, 1.0);
                    bwin.dirty = false;
                }
            }
        }

        if let Some(pk) = &mut picker_state {
            let mons: Vec<Monitor> = bars.iter().map(|b| b.mon.clone()).collect();
            pk.paint(&mut g, &mons);
        }

        // 5. Uyku (boşta sıfır işlemci)
        let timeout = if moving || picker_state.is_some() { 16 } else { 500 };
        let mut fds = [
            PollFd { fd: x11_fd, events: POLLIN, revents: 0 },
            PollFd { fd: wake_fd, events: POLLIN, revents: 0 },
        ];
        unsafe {
            poll(fds.as_mut_ptr(), 2, timeout);
        }
    }

    // Temiz çıkış
    close_panel(dpy, &mut panel);
    if let Some((_, bwin, _, _)) = bubble {
        bwin.destroy(dpy);
    }
    picker_win.destroy(dpy);
    for b in &bars {
        b.destroy(dpy);
    }
    unsafe {
        XCloseDisplay(dpy);
    }
    if !keep_panel {
        bar::restore();
    }
}

// ---- Yardımcılar ----

fn find_bar_win(bars: &[ScreenBar], win: Window) -> Option<(usize, usize)> {
    for (bi, b) in bars.iter().enumerate() {
        for (wi, w) in b.wins.iter().enumerate() {
            if w.win == win {
                return Some((bi, wi));
            }
        }
    }
    None
}

fn cursor_monitor(dpy: *mut Display, root: Window, bars: &[ScreenBar]) -> usize {
    let p = shell::cursor_pos(dpy, root);
    bars.iter().position(|b| b.mon.area.contains(p)).unwrap_or(0)
}

fn sync_windows(dpy: *mut Display, root: Window, g: &Gfx, bars: &mut [ScreenBar]) {
    let mut own = vec![];
    for b in bars.iter() {
        own.extend_from_slice(&b.own_windows());
    }
    let open = shell::app_windows(dpy, root, &own);
    let front = shell::active_window(dpy, root);
    for b in bars.iter_mut() {
        if b.dock.sync(dpy, g, &open, front) {
            b.wins[DOCK].dirty = true;
        }
    }
}

fn left_metrics(vol: f32) -> Vec<(&'static str, String, Color)> {
    let p = pal();
    let mut out = vec![];
    let bat = sensors::HEADSET.load(Relaxed);
    if bat >= 0 {
        let pct = bat & 0xFF;
        let chg = (bat & CHARGING) != 0;
        let col = if chg { p.good } else if pct <= LOW_BAT { p.bad } else { p.text };
        out.push((if chg { "\u{E945}" } else { "\u{E83F}" }, format!("%{pct}"), col));
    }
    let cpu = sensors::CPU.load(Relaxed);
    if cpu > 0 {
        let col = if cpu >= 85 { p.bad } else if cpu >= 70 { p.warn } else { p.text };
        out.push(("\u{E950}", format!("{cpu}°"), col));
    }
    let gpu = sensors::GPU.load(Relaxed);
    if gpu > 0 {
        let col = if gpu >= 82 { p.bad } else if gpu >= 70 { p.warn } else { p.text };
        out.push(("\u{E9CA}", format!("{gpu}°"), col));
    }
    let vglyph = if vol < 0.005 { "\u{E74F}" } else if vol < 0.35 { "\u{E993}" } else if vol < 0.7 { "\u{E994}" } else { "\u{E995}" };
    out.push((vglyph, format!("%{:.0}", vol * 100.0), p.text));
    out
}

fn music_button_at(x: f32, y: f32, height: f32) -> Option<usize> {
    let bx = MUSIC_W - 96.0;
    if y < 0.0 || y > height || x < bx || x > MUSIC_W - 6.0 {
        return None;
    }
    Some(((x - bx) / 30.0).clamp(0.0, 2.0) as usize)
}

fn tools_button_at(x: f32) -> Option<usize> {
    if x < 0.0 || x > TOOLS_W {
        return None;
    }
    Some(if x < TOOLS_W / 2.0 { 0 } else { 1 })
}

fn paint_all_bars(
    dpy: *mut Display,
    g: &mut Gfx,
    bars: &mut [ScreenBar],
    look: &Look,
    vol: f32,
    shelf_count: usize,
    cached_art: &mut Option<(String, Bitmap)>,
) {
    let metrics = left_metrics(vol);
    let left_w = (metrics.len() as f32 * 64.0 + 16.0).max(86.0);
    let media_now = media::NOW.lock().unwrap();
    let has_media = media_now.as_ref().is_some_and(|t| !t.title.is_empty());
    let track_title = media_now.as_ref().map(|t| t.title.clone()).unwrap_or_default();
    let track_artist = media_now.as_ref().map(|t| t.artist.clone()).unwrap_or_default();
    let track_playing = media_now.as_ref().is_some_and(|t| t.playing);
    if let Some(t) = media_now.as_ref() {
        let key = format!("{}|{}", t.title, t.artist);
        if cached_art.as_ref().is_none_or(|c| c.0 != key) {
            *cached_art = t.art.as_ref().and_then(|(b, w, h)| Some((key, g.bitmap(b, *w, *h)?)));
        }
    } else {
        *cached_art = None;
    }
    drop(media_now);

    let t = local_time();
    let clock_str = format!("{:02}:{:02}", t.hour, t.minute);
    let date_str = format!("{} {}", t.day, &MONTHS[(t.month as usize).saturating_sub(1).min(11)][..3.min(MONTHS[(t.month as usize).saturating_sub(1).min(11)].len())]);

    for bar in bars.iter_mut() {
        let scale = bar.scale(look);
        g.scale = scale;
        let px = |v: f32| (v * scale).ceil() as i32;
        let hide_px = (bar.hide_y.x * scale).round() as i32;
        let base_y = bar.mon.area.bottom - px(look.height + MARGIN + EDGE) + hide_px;

        // 1. Sol göstergeler adası
        if bar.wins[LEFT].dirty {
            let pw = px(left_w + EDGE * 2.0);
            let ph = px(look.height + EDGE * 2.0);
            bar.wins[LEFT].fit(pw, ph);
            bar.wins[LEFT].show(dpy);
            let glow = bar.glows[LEFT].x;
            if let Some(s) = &bar.wins[LEFT].surf {
                g.draw(s, |g| {
                    g.shift(EDGE, EDGE);
                    g.island(rect(0.0, 0.0, left_w, look.height), glow);
                    let each = (left_w - 16.0) / metrics.len().max(1) as f32;
                    for (i, (glyph, val, col)) in metrics.iter().enumerate() {
                        let x = 8.0 + i as f32 * each;
                        g.text(glyph, &g.icons, rect(x, 0.0, 22.0, look.height), col.alpha(0.85));
                        g.text(val, &g.value, rect(x + 22.0, 0.0, each - 22.0, look.height), *col);
                    }
                });
                let x = bar.mon.area.left + px(MARGIN - EDGE);
                g.push(dpy, bar.wins[LEFT].win, s, Point { x, y: base_y }, 1.0);
                bar.wins[LEFT].dirty = false;
            }
        }

        // 2. Orta Dock adası
        if bar.wins[DOCK].dirty {
            let room = bar.dock.room().min((bar.mon.area.width() as f32 / scale) - left_w - CLOCK_W - TOOLS_W - 60.0).max(160.0);
            let pw = px(room + EDGE * 2.0);
            let ph = px(look.height + dock::HEADROOM + EDGE * 2.0);
            bar.wins[DOCK].fit(pw, ph);
            bar.wins[DOCK].show(dpy);
            if let Some(s) = &bar.wins[DOCK].surf {
                let cx = room / 2.0 + EDGE;
                let top = dock::HEADROOM + EDGE;
                g.draw(s, |g| {
                    g.shift(cx, 0.0);
                    bar.dock.paint(g, top, look.height);
                });
                let x = bar.mon.area.left + (bar.mon.area.width() - pw) / 2;
                let y = bar.mon.area.bottom - px(look.height + dock::HEADROOM + MARGIN + EDGE) + hide_px;
                g.push(dpy, bar.wins[DOCK].win, s, Point { x, y }, 1.0);
                bar.wins[DOCK].dirty = false;
            }
        }

        // 3. Sağ: Saat adası
        let clock_x = bar.mon.area.right - px(CLOCK_W + MARGIN + EDGE);
        if bar.wins[CLOCK].dirty {
            let pw = px(CLOCK_W + EDGE * 2.0);
            let ph = px(look.height + EDGE * 2.0);
            bar.wins[CLOCK].fit(pw, ph);
            bar.wins[CLOCK].show(dpy);
            let glow = bar.glows[CLOCK].x;
            if let Some(s) = &bar.wins[CLOCK].surf {
                g.draw(s, |g| {
                    let p = pal();
                    g.shift(EDGE, EDGE);
                    g.island(rect(0.0, 0.0, CLOCK_W, look.height), glow);
                    g.text(&clock_str, &g.clock, rect(4.0, 4.0, CLOCK_W - 8.0, look.height * 0.56), p.text);
                    g.text(&date_str, &g.small, rect(4.0, look.height * 0.54, CLOCK_W - 8.0, look.height * 0.38), p.faint);
                });
                g.push(dpy, bar.wins[CLOCK].win, s, Point { x: clock_x, y: base_y }, 1.0);
                bar.wins[CLOCK].dirty = false;
            }
        }

        // 4. Sağ: Araçlar adası (İndirilenler + Raf)
        let tools_x = clock_x - px(TOOLS_W + GAP);
        if bar.wins[TOOLS].dirty {
            let pw = px(TOOLS_W + EDGE * 2.0);
            let ph = px(look.height + EDGE * 2.0);
            bar.wins[TOOLS].fit(pw, ph);
            bar.wins[TOOLS].show(dpy);
            let glow = bar.glows[TOOLS].x;
            let thov = bar.tools_hover;
            if let Some(s) = &bar.wins[TOOLS].surf {
                g.draw(s, |g| {
                    let p = pal();
                    g.shift(EDGE, EDGE);
                    g.island(rect(0.0, 0.0, TOOLS_W, look.height), glow * 0.5);
                    let half = TOOLS_W / 2.0;
                    let r0 = rect(4.0, 4.0, half - 6.0, look.height - 8.0);
                    let r1 = rect(half + 2.0, 4.0, half - 6.0, look.height - 8.0);
                    hover_fill(g, r0, 10.0, (thov == Some(0)) as i32 as f32);
                    hover_fill(g, r1, 10.0, (thov == Some(1)) as i32 as f32);
                    g.text("\u{E896}", &g.icons, r0, p.text);
                    g.text("\u{E7B8}", &g.icons, r1, if shelf_count > 0 { p.accent } else { p.text });
                    if shelf_count > 0 {
                        let br = rect(r1.right - 14.0, r1.top + 1.0, 14.0, 14.0);
                        g.fill(br, 7.0, p.accent);
                        g.text(&shelf_count.min(9).to_string(), &g.bolt, br, p.on_accent);
                    }
                });
                g.push(dpy, bar.wins[TOOLS].win, s, Point { x: tools_x, y: base_y }, 1.0);
                bar.wins[TOOLS].dirty = false;
            }
        }

        // 5. Müzik adası (bir şey çalarken görünür)
        if has_media {
            if bar.wins[MUSIC].dirty {
                let pw = px(MUSIC_W + EDGE * 2.0);
                let ph = px(look.height + EDGE * 2.0);
                bar.wins[MUSIC].fit(pw, ph);
                bar.wins[MUSIC].show(dpy);
                let glow = bar.glows[MUSIC].x;
                let mhov = bar.music_hover;
                if let Some(s) = &bar.wins[MUSIC].surf {
                    g.draw(s, |g| {
                        let p = pal();
                        g.shift(EDGE, EDGE);
                        g.island(rect(0.0, 0.0, MUSIC_W, look.height), glow * 0.5);
                        let art_s = (look.height - 12.0).max(24.0);
                        let ar = rect(7.0, (look.height - art_s) / 2.0, art_s, art_s);
                        if let Some((_, b)) = cached_art.as_ref() {
                            g.image_round(b, ar, 8.0);
                        } else {
                            g.fill(ar, 8.0, p.accent.alpha(0.18));
                            g.text("\u{E8D6}", &g.icons, ar, p.accent);
                        }
                        let tx = ar.right + 8.0;
                        let tw = MUSIC_W - tx - 98.0;
                        g.text(&track_title, &g.label, rect(tx, 5.0, tw, look.height * 0.48), p.text);
                        g.text(&track_artist, &g.tiny, rect(tx, look.height * 0.48, tw, look.height * 0.40), p.faint);
                        let bx = MUSIC_W - 96.0;
                        let glyphs = ["\u{E892}", if track_playing { "\u{E769}" } else { "\u{E768}" }, "\u{E893}"];
                        for (i, gl) in glyphs.iter().enumerate() {
                            let br = rect(bx + i as f32 * 30.0, (look.height - 30.0) / 2.0, 28.0, 30.0);
                            hover_fill(g, br, 8.0, (mhov == Some(i)) as i32 as f32);
                            g.text(gl, &g.icons, br, if i == 1 { p.accent } else { p.text });
                        }
                    });
                    let x = tools_x - px(MUSIC_W + GAP);
                    g.push(dpy, bar.wins[MUSIC].win, s, Point { x, y: base_y }, 1.0);
                    bar.wins[MUSIC].dirty = false;
                }
            }
        } else {
            bar.wins[MUSIC].hide(dpy);
        }
    }
}

// ---- Açılır panel yönetimi ----

fn open_panel(
    dpy: *mut Display,
    root: Window,
    vinfo: &XVisualInfo,
    cmap: Colormap,
    slot: &mut Option<ActivePanel>,
    kind: PanelKind,
    anchor: Anchor,
    focus_keys: bool,
) {
    close_panel(dpy, slot);
    let mut win = XWin::new(dpy, root, vinfo, cmap, focus_keys);
    win.show(dpy);
    if focus_keys {
        unsafe {
            XSetInputFocus(dpy, win.win, RevertToPointerRoot, CurrentTime);
            XFlush(dpy);
        }
    }
    keys::PANEL_OPEN.store(true, Relaxed);
    let mut rise = Spring::new(14.0, 560.0, 0.05);
    rise.to = 0.0;
    *slot = Some(ActivePanel { kind, anchor, win, rise, look_mode: false, mixer_apps: vec![] });
}

fn close_panel(dpy: *mut Display, slot: &mut Option<ActivePanel>) {
    if let Some(p) = slot.take() {
        p.win.destroy(dpy);
    }
    keys::PANEL_OPEN.store(false, Relaxed);
}

fn bar_scale(bars: &[ScreenBar], anchor: &Anchor, look: &Look) -> f32 {
    let idx = match *anchor {
        Anchor::Left(i) | Anchor::Center(i) | Anchor::Right(i) | Anchor::At(i, _) => i,
    };
    bars.get(idx).or_else(|| bars.first()).map_or(look.size, |b| b.scale(look))
}

#[allow(clippy::too_many_arguments)]
fn paint_panel(
    dpy: *mut Display,
    g: &mut Gfx,
    p: &mut ActivePanel,
    bars: &[ScreenBar],
    look: &Look,
    start: &mut Start,
    find: &mut Find,
    center: &mut Center,
    files: &mut Files,
    shelf: &mut Shelf,
    phone: &mut Phone,
    model: &mut Model,
) {
    let idx = match p.anchor {
        Anchor::Left(i) | Anchor::Center(i) | Anchor::Right(i) | Anchor::At(i, _) => i,
    };
    let bar = &bars[idx.min(bars.len() - 1)];
    let scale = bar.scale(look);
    g.scale = scale;
    let (vw, vh) = match &p.kind {
        PanelKind::Menu(l) => l.size(),
        PanelKind::Start => start.size(),
        PanelKind::Find => find.size(),
        PanelKind::Center => center.size(),
        PanelKind::Files => files.size(),
        PanelKind::Shelf => shelf.size(),
        PanelKind::Phone => phone.size(),
        PanelKind::Model => model.size(),
    };
    let px = |v: f32| (v * scale).ceil() as i32;
    let pw = px(vw + EDGE * 2.0);
    let ph = px(vh + EDGE * 2.0);
    p.win.fit(pw, ph);
    let Some(s) = &p.win.surf else { return };
    g.draw(s, |g| {
        g.shift(EDGE, EDGE);
        match &mut p.kind {
            PanelKind::Menu(l) => l.paint(g),
            PanelKind::Start => start.paint(g),
            PanelKind::Find => find.paint(g),
            PanelKind::Center => center.paint(g),
            PanelKind::Files => files.paint(g),
            PanelKind::Shelf => shelf.paint(g),
            PanelKind::Phone => phone.paint(g),
            PanelKind::Model => model.paint(g),
        }
    });

    let mon = &bar.mon.area;
    let x = match p.anchor {
        Anchor::Left(_) => mon.left + px(MARGIN - EDGE),
        Anchor::Center(_) => mon.left + (mon.width() - pw) / 2,
        Anchor::Right(_) => mon.right - pw - px(MARGIN - EDGE),
        Anchor::At(_, ax) => (ax - pw / 2).clamp(mon.left + 4, (mon.right - pw - 4).max(mon.left)),
    };
    let y = if matches!(p.kind, PanelKind::Find | PanelKind::Model) {
        mon.top + (mon.height() - ph) / 2 + (p.rise.x * scale) as i32
    } else {
        mon.bottom - ph - px(look.height + MARGIN + GAP - EDGE) + (p.rise.x * scale) as i32
    };
    let alpha = (1.0 - p.rise.x / 18.0).clamp(0.0, 1.0);
    g.push(dpy, p.win.win, s, Point { x, y }, alpha);
    p.win.dirty = false;
}

// ---- Menü oluşturucular ----

fn build_audio_menu(vol: f32) -> List {
    let mut rows = vec![Row::Caption("Ses seviyesi".into()), Row::Volume];
    let outs = audio::outputs();
    if !outs.is_empty() {
        rows.push(Row::Caption("Ses çıkışı".into()));
        for o in outs {
            rows.push(Row::Item {
                glyph: "\u{E767}",
                text: o.name,
                note: String::new(),
                on: o.current,
                act: Act::Output(o.id),
            });
        }
    }
    rows.push(Row::Caption("Hızlı araçlar".into()));
    rows.push(item("\u{E767}", "Uygulama ses mikseri", Act::Mixer));
    rows.push(item("\u{EF3C}", "Ekrandan renk seç", Act::PickColor));
    rows.push(item("\u{E8EA}", "Telefondan dosya al", Act::Phone));
    rows.push(item("\u{E790}", "Boyut, renk ve stil", Act::Look));
    List::new(296.0, rows, vol)
}

fn build_mintbar_menu(look: &Look) -> List {
    let mut rows = vec![
        Row::Caption("MintBar".into()),
        item("\u{E721}", "Ara  (Alt + Boşluk)", Act::Find(String::new())),
        item("\u{E896}", "İndirilenler", Act::Files),
        item("\u{E7B8}", "Dosya Rafı", Act::Shelf),
        item("\u{E8EA}", "Telefondan dosya al", Act::Phone),
        item("\u{EF3C}", "Ekrandan renk seç  (Super+Shift+C)", Act::PickColor),
    ];
    let recents = picker::recent();
    if !recents.is_empty() {
        rows.push(Row::Paints(recents));
    }
    rows.extend([
        Row::Caption("Ayarlar".into()),
        item("\u{E790}", "Boyut, renk ve stil", Act::Look),
        Row::Item { glyph: "\u{E70D}", text: "Akıllı gizlenme".into(), note: String::new(), on: look.smart, act: Act::SmartHide },
        Row::Item { glyph: "\u{E713}", text: "PC açılınca MintBar gelsin".into(), note: String::new(), on: shell::autostart(), act: Act::Autostart },
        item("\u{E711}", "MintBar'ı kapat (Cinnamon'a dön)", Act::Quit),
    ]);
    List::new(296.0, rows, 0.0)
}

fn build_look_menu(look: &Look) -> (List, Vec<Slider>) {
    let rows = vec![
        Row::Caption("Görünüm".into()),
        Row::Split(
            THEMES
                .iter()
                .enumerate()
                .map(|(i, n)| (n.to_string(), look.theme as usize == i, Act::Theme(i as u8)))
                .collect(),
        ),
        Row::Caption("Köşeler".into()),
        Row::Split(
            SHAPES
                .iter()
                .enumerate()
                .map(|(i, n)| (n.to_string(), look.shape as usize == i, Act::Shape(i as u8)))
                .collect(),
        ),
        Row::Caption("Vurgu rengi".into()),
        Row::Colors(look.accent),
        Row::Caption("Ölçüler".into()),
        Row::Tune(0, "Boyut", format!("%{:.0}", look.size * 100.0)),
        Row::Tune(1, "Kalınlık", format!("{:.0}", look.height)),
        Row::Tune(2, "Büyüme", format!("%{:.0}", look.grow * 100.0)),
        Row::Tune(3, "Opaklık", format!("%{:.0}", look.opacity * 100.0)),
        item("\u{E777}", "Varsayılanlara dön", Act::LookReset),
    ];
    let sliders = vec![
        Slider::new((look.size - 0.7) / 0.65),
        Slider::new((look.height - 38.0) / 24.0),
        Slider::new(look.grow / 1.2),
        Slider::new((look.opacity - 0.45) / 0.55),
    ];
    let mut list = List::new(306.0, rows, 0.0);
    list.tunes = sliders;
    (list, vec![])
}

fn build_dock_item_menu(it: &dock::Item, multi_screen: bool) -> List {
    let mut rows = vec![Row::Caption(it.name.clone())];
    if let Some(link) = &it.link {
        rows.push(item("\u{E768}", "Yeni pencere aç", Act::Launch(link.clone())));
        rows.push(item("\u{E718}", "Dock'tan kaldır", Act::Unpin(it.key.clone())));
    } else {
        rows.push(item(
            "\u{E718}",
            "Dock'a sabitle",
            Act::Pin(Pin {
                name: it.name.clone(),
                link: it.key.clone(),
                key: it.key.clone(),
                icon: it.icon_name.clone(),
            }),
        ));
    }
    if multi_screen {
        if let Some(&w) = it.windows.first() {
            rows.push(item("\u{E7F4}", "Diğer ekrana taşı", Act::NextScreen(w)));
        }
    }
    if !it.windows.is_empty() {
        rows.push(item("\u{E711}", "Pencereyi kapat", Act::Close(it.windows.clone())));
    }
    List::new(250.0, rows, 0.0)
}

fn build_power_menu() -> List {
    List::new(
        220.0,
        vec![
            Row::Caption("Güç".into()),
            item("\u{E72E}", "Ekranı kilitle", Act::Lock),
            item("\u{E708}", "Uyku", Act::Sleep),
            item("\u{E777}", "Yeniden başlat", Act::Restart),
            item("\u{E7E8}", "Bilgisayarı kapat", Act::Shutdown),
        ],
        0.0,
    )
}

fn show_bubble_vol(dpy: *mut Display, vinfo: &XVisualInfo, cmap: Colormap, root: Window, slot: &mut Option<(Bubble, XWin, Instant, usize)>, vol: f32, name: Option<String>, bi: usize) {
    if let Some((b, w, since, bbi)) = slot {
        b.text = None;
        b.name = name;
        b.slider.set(vol);
        *since = Instant::now();
        *bbi = bi;
        w.dirty = true;
    } else {
        let win = XWin::new(dpy, root, vinfo, cmap, false);
        *slot = Some((Bubble { slider: Slider::new(vol), text: None, name }, win, Instant::now(), bi));
    }
}

fn show_bubble_text(dpy: *mut Display, vinfo: &XVisualInfo, cmap: Colormap, root: Window, slot: &mut Option<(Bubble, XWin, Instant, usize)>, text: String, bi: usize) {
    if let Some((b, w, since, bbi)) = slot {
        b.text = Some(text);
        b.name = None;
        *since = Instant::now();
        *bbi = bi;
        w.dirty = true;
    } else {
        let win = XWin::new(dpy, root, vinfo, cmap, false);
        *slot = Some((Bubble { slider: Slider::new(0.0), text: Some(text), name: None }, win, Instant::now(), bi));
    }
}

// ---- View dağıtıcıları ----

#[allow(clippy::too_many_arguments)]
fn view_moved(k: &mut PanelKind, x: f32, y: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> bool {
    match k {
        PanelKind::Menu(l) => l.moved(x, y),
        PanelKind::Start => start.moved(x, y),
        PanelKind::Find => find.moved(x, y),
        PanelKind::Center => center.moved(x, y),
        PanelKind::Files => files.moved(x, y),
        PanelKind::Shelf => shelf.moved(x, y),
        PanelKind::Phone => phone.moved(x, y),
        PanelKind::Model => model.moved(x, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_left(k: &mut PanelKind, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> bool {
    match k {
        PanelKind::Menu(l) => l.left(),
        PanelKind::Start => start.left(),
        PanelKind::Find => find.left(),
        PanelKind::Center => center.left(),
        PanelKind::Files => files.left(),
        PanelKind::Shelf => shelf.left(),
        PanelKind::Phone => phone.left(),
        PanelKind::Model => model.left(),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_step(k: &mut PanelKind, dt: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> bool {
    match k {
        PanelKind::Menu(l) => l.step(dt),
        PanelKind::Start => start.step(dt),
        PanelKind::Find => find.step(dt),
        PanelKind::Center => center.step(dt),
        PanelKind::Files => files.step(dt),
        PanelKind::Shelf => shelf.step(dt),
        PanelKind::Phone => phone.step(dt),
        PanelKind::Model => model.step(dt),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_down(k: &mut PanelKind, x: f32, y: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> Option<Act> {
    match k {
        PanelKind::Menu(l) => l.down(x, y),
        PanelKind::Start => start.down(x, y),
        PanelKind::Find => find.down(x, y),
        PanelKind::Center => center.down(x, y),
        PanelKind::Files => files.down(x, y),
        PanelKind::Shelf => shelf.down(x, y),
        PanelKind::Phone => phone.down(x, y),
        PanelKind::Model => model.down(x, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_drag(k: &mut PanelKind, x: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> Option<Act> {
    match k {
        PanelKind::Menu(l) => l.drag(x),
        PanelKind::Start => start.drag(x),
        PanelKind::Find => find.drag(x),
        PanelKind::Center => center.drag(x),
        PanelKind::Files => files.drag(x),
        PanelKind::Shelf => shelf.drag(x),
        PanelKind::Phone => phone.drag(x),
        PanelKind::Model => model.drag(x),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_click(k: &mut PanelKind, x: f32, y: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> Option<Act> {
    match k {
        PanelKind::Menu(l) => l.click(x, y),
        PanelKind::Start => start.click(x, y),
        PanelKind::Find => find.click(x, y),
        PanelKind::Center => center.click(x, y),
        PanelKind::Files => files.click(x, y),
        PanelKind::Shelf => shelf.click(x, y),
        PanelKind::Phone => phone.click(x, y),
        PanelKind::Model => model.click(x, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_right(k: &mut PanelKind, x: f32, y: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> Option<Act> {
    match k {
        PanelKind::Menu(l) => l.right(x, y),
        PanelKind::Start => start.right(x, y),
        PanelKind::Find => find.right(x, y),
        PanelKind::Center => center.right(x, y),
        PanelKind::Files => files.right(x, y),
        PanelKind::Shelf => shelf.right(x, y),
        PanelKind::Phone => phone.right(x, y),
        PanelKind::Model => model.right(x, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn view_wheel(k: &mut PanelKind, y: f32, n: f32, start: &mut Start, find: &mut Find, center: &mut Center, files: &mut Files, shelf: &mut Shelf, phone: &mut Phone, model: &mut Model) -> bool {
    match k {
        PanelKind::Menu(l) => l.wheel_at(y, n),
        PanelKind::Start => start.wheel_at(y, n),
        PanelKind::Find => find.wheel_at(y, n),
        PanelKind::Center => center.wheel_at(y, n),
        PanelKind::Files => files.wheel_at(y, n),
        PanelKind::Shelf => shelf.wheel_at(y, n),
        PanelKind::Phone => phone.wheel_at(y, n),
        PanelKind::Model => model.wheel_at(y, n),
    }
}

// ---- Eylem işleyici ----

#[allow(clippy::too_many_arguments)]
fn run_act(
    act: Act,
    dpy: *mut Display,
    root: Window,
    vinfo: &XVisualInfo,
    cmap: Colormap,
    g: &mut Gfx,
    bars: &mut [ScreenBar],
    look: &mut Look,
    pins: &mut Vec<Pin>,
    panel: &mut Option<ActivePanel>,
    bubble: &mut Option<(Bubble, XWin, Instant, usize)>,
    picker_state: &mut Option<Picker>,
    picker_win: &XWin,
    start: &mut Start,
    find: &mut Find,
    center: &mut Center,
    files: &mut Files,
    shelf: &mut Shelf,
    phone: &mut Phone,
    model: &mut Model,
    media_tx: &std::sync::mpsc::Sender<media::Ask>,
    trash_tx: &std::sync::mpsc::Sender<trash::Job>,
    cached_vol: &mut f32,
) {
    let cur_mon = cursor_monitor(dpy, root, bars);
    match act {
        Act::Start => {
            start.open();
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Start, Anchor::Center(cur_mon), true);
        }
        Act::Focus(w) => {
            close_panel(dpy, panel);
            shell::focus_window(dpy, root, w);
        }
        Act::Close(ws) => {
            close_panel(dpy, panel);
            for w in ws {
                shell::close_window(dpy, root, w);
            }
        }
        Act::NextScreen(w) => {
            close_panel(dpy, panel);
            let mons: Vec<Monitor> = bars.iter().map(|b| b.mon.clone()).collect();
            shell::move_to_next_screen(dpy, root, w, &mons);
        }
        Act::Launch(cmd) => {
            close_panel(dpy, panel);
            shell::launch(&cmd);
        }
        Act::Pin(pin) => {
            close_panel(dpy, panel);
            if !pins.iter().any(|p| p.key == pin.key) {
                pins.push(pin);
                shell::save_pins(pins);
                for b in bars.iter_mut() {
                    b.dock.set_pins(g, pins);
                    b.wins[DOCK].dirty = true;
                }
            }
        }
        Act::Unpin(key) => {
            close_panel(dpy, panel);
            pins.retain(|p| p.key != key);
            shell::save_pins(pins);
            for b in bars.iter_mut() {
                b.dock.set_pins(g, pins);
                b.wins[DOCK].dirty = true;
            }
        }
        Act::Output(id) => {
            audio::set_default(&id);
            *cached_vol = audio::volume();
            let list = build_audio_menu(*cached_vol);
            if let Some(p) = panel {
                p.kind = PanelKind::Menu(list);
                p.win.dirty = true;
            }
        }
        Act::Volume(v) => {
            *cached_vol = v.clamp(0.0, 1.0);
            audio::set_volume(*cached_vol);
            for b in bars.iter_mut() {
                b.wins[LEFT].dirty = true;
            }
            if let Some(p) = panel {
                p.win.dirty = true;
            }
        }
        Act::Mixer => {
            let apps = audio::apps();
            let mut rows = vec![Row::Caption("Uygulama sesleri".into())];
            let mut sliders = vec![];
            if apps.is_empty() {
                rows.push(Row::Caption("Şu an ses çalan uygulama yok".into()));
            } else {
                for (i, a) in apps.iter().enumerate() {
                    let icon = image::icon_pixels(&a.key, 32).and_then(|(b, w, h)| g.bitmap(&b, w, h));
                    rows.push(Row::Mix(i, a.name.clone(), icon));
                    sliders.push(Slider::new(a.level));
                }
            }
            let mut list = List::new(330.0, rows, *cached_vol);
            list.tunes = sliders;
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Menu(list), Anchor::Left(cur_mon), false);
            if let Some(p) = panel {
                p.mixer_apps = apps;
            }
        }
        Act::Look => {
            let (list, _) = build_look_menu(look);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Menu(list), Anchor::Center(cur_mon), false);
            if let Some(p) = panel {
                p.look_mode = true;
            }
        }
        Act::Tune(n, v) => {
            if let Some(p) = panel {
                if p.look_mode {
                    match n {
                        0 => look.size = (0.7 + v * 0.65).clamp(0.7, 1.35),
                        1 => look.height = (38.0 + v * 24.0).clamp(38.0, 62.0),
                        2 => look.grow = (v * 1.2).clamp(0.0, 1.2),
                        3 => look.opacity = (0.45 + v * 0.55).clamp(0.45, 1.0),
                        _ => {}
                    }
                    look.save();
                    theme::apply(look);
                    for b in bars.iter_mut() {
                        b.dock.set_look(look);
                        b.mark_all_dirty();
                    }
                    let (nl, _) = build_look_menu(look);
                    p.kind = PanelKind::Menu(nl);
                    p.win.dirty = true;
                } else if let Some(app) = p.mixer_apps.get_mut(n) {
                    app.set(v);
                    p.win.dirty = true;
                }
            }
        }
        Act::Theme(t) => {
            look.theme = t;
            theme::forget_wallpaper();
            look.save();
            theme::apply(look);
            for b in bars.iter_mut() {
                b.mark_all_dirty();
            }
            let (list, _) = build_look_menu(look);
            if let Some(p) = panel {
                p.kind = PanelKind::Menu(list);
                p.win.dirty = true;
            }
        }
        Act::Shape(s) => {
            look.shape = s;
            look.save();
            theme::apply(look);
            for b in bars.iter_mut() {
                b.mark_all_dirty();
            }
            let (list, _) = build_look_menu(look);
            if let Some(p) = panel {
                p.kind = PanelKind::Menu(list);
                p.win.dirty = true;
            }
        }
        Act::Accent(a) => {
            look.accent = a;
            theme::forget_wallpaper();
            look.save();
            theme::apply(look);
            for b in bars.iter_mut() {
                b.mark_all_dirty();
            }
            let (list, _) = build_look_menu(look);
            if let Some(p) = panel {
                p.kind = PanelKind::Menu(list);
                p.win.dirty = true;
            }
        }
        Act::LookReset => {
            *look = Look::DEFAULT;
            look.save();
            theme::apply(look);
            for b in bars.iter_mut() {
                b.dock.set_look(look);
                b.mark_all_dirty();
            }
            let (list, _) = build_look_menu(look);
            if let Some(p) = panel {
                p.kind = PanelKind::Menu(list);
                p.win.dirty = true;
            }
        }
        Act::SmartHide => {
            look.smart = !look.smart;
            look.save();
            close_panel(dpy, panel);
            show_bubble_text(dpy, vinfo, cmap, root, bubble, if look.smart { "Akıllı gizlenme açık".into() } else { "Akıllı gizlenme kapalı".into() }, cur_mon);
        }
        Act::Autostart => {
            let next = !shell::autostart();
            shell::set_autostart(next);
            close_panel(dpy, panel);
            show_bubble_text(dpy, vinfo, cmap, root, bubble, if next { "Otomatik başlatma açıldı".into() } else { "Otomatik başlatma kapatıldı".into() }, cur_mon);
        }
        Act::NoteOpen(id) | Act::NoteDrop(id) => {
            toasts::drop_note(id);
            center.receive(toasts::all());
            if let Some(p) = panel {
                p.win.dirty = true;
            }
        }
        Act::NoteClear => {
            toasts::clear();
            center.receive(vec![]);
            if let Some(p) = panel {
                p.win.dirty = true;
            }
        }
        Act::App(id) => {
            start.record_use(&id);
            close_panel(dpy, panel);
            shell::launch(&id);
        }
        Act::AppMenu(idx) => {
            if let Some(app) = start.apps.get(idx).cloned() {
                let pinned = pins.iter().any(|p| p.key == app.key);
                let mut rows = vec![Row::Caption(app.name.clone()), item("\u{E768}", "Aç", Act::App(app.id.clone()))];
                if pinned {
                    rows.push(item("\u{E718}", "Dock'tan kaldır", Act::Unpin(app.key)));
                } else {
                    let link = app.link();
                    rows.push(item(
                        "\u{E718}",
                        "Dock'a sabitle",
                        Act::Pin(Pin { name: app.name, link, key: app.key, icon: app.icon_name }),
                    ));
                }
                let list = List::new(240.0, rows, 0.0);
                open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Menu(list), Anchor::Center(cur_mon), false);
            }
        }
        Act::PowerMenu => {
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Menu(build_power_menu()), Anchor::Center(cur_mon), false);
        }
        Act::Lock => {
            close_panel(dpy, panel);
            shell::power_lock();
        }
        Act::Sleep => {
            close_panel(dpy, panel);
            shell::power_sleep();
        }
        Act::Restart => {
            close_panel(dpy, panel);
            shell::power_restart();
        }
        Act::Shutdown => {
            close_panel(dpy, panel);
            shell::power_shutdown();
        }
        Act::Quit => {
            QUIT_SIGNAL.store(true, Relaxed);
        }
        Act::Find(q) => {
            let apps = start.search_hits(&q, 4);
            find.open(q, apps, g, MSG_FIND);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Find, Anchor::Center(cur_mon), true);
        }
        Act::OpenFile(p) => {
            close_panel(dpy, panel);
            shell::open_path(&p);
        }
        Act::Copy(s) => {
            if let Some(b) = bars.first() {
                clip::copy(dpy, b.wins[LEFT].win, &s);
            }
            close_panel(dpy, panel);
            show_bubble_text(dpy, vinfo, cmap, root, bubble, "Panoya kopyalandı".into(), cur_mon);
        }
        Act::Source(i) => {
            let _ = media_tx.send(media::Ask::Pick(i));
            close_panel(dpy, panel);
        }
        Act::PickColor => {
            close_panel(dpy, panel);
            let mons: Vec<Monitor> = bars.iter().map(|b| b.mon.clone()).collect();
            *picker_state = Picker::new(dpy, root, picker_win.win, &mons);
        }
        Act::Color(c) => {
            let h = picker::hex(c);
            if let Some(b) = bars.first() {
                clip::copy(dpy, b.wins[LEFT].win, &h);
            }
            close_panel(dpy, panel);
            show_bubble_text(dpy, vinfo, cmap, root, bubble, format!("{h} kopyalandı"), cur_mon);
        }
        Act::Shelf => {
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Shelf, Anchor::Right(cur_mon), false);
        }
        Act::ShelfDrop(i) => {
            shelf.drop_at(i);
            for b in bars.iter_mut() {
                b.wins[TOOLS].dirty = true;
            }
            if let Some(p) = panel {
                p.win.dirty = true;
            }
        }
        Act::ShelfClear => {
            shelf.clear();
            for b in bars.iter_mut() {
                b.wins[TOOLS].dirty = true;
            }
            if let Some(p) = panel {
                p.win.dirty = true;
            }
        }
        Act::Files => {
            files.refresh();
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Files, Anchor::Right(cur_mon), false);
        }
        Act::Explorer(dir) => {
            close_panel(dpy, panel);
            shell::open_folder(&dir);
        }
        Act::Code(dir) => {
            close_panel(dpy, panel);
            shell::open_code(&dir);
        }
        Act::Settings => {
            close_panel(dpy, panel);
            shell::open_settings();
        }
        Act::ConvertMenu => {
            let paths = shelf.paths();
            let list_choices = convert::choices(&paths);
            let mut rows = vec![Row::Caption("Dönüştür".into())];
            if list_choices.is_empty() {
                rows.push(Row::Caption("Uygun dosya yok".into()));
            } else {
                for (id, glyph, text, n) in list_choices {
                    rows.push(Row::Item {
                        glyph,
                        text: text.into(),
                        note: format!("{n} dosya"),
                        on: false,
                        act: Act::Convert(id),
                    });
                }
            }
            let list = List::new(280.0, rows, 0.0);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Menu(list), Anchor::Right(cur_mon), false);
        }
        Act::Convert(kind) => {
            let paths = shelf.paths();
            shelf.work = Some(convert::start(kind, paths, MSG_CONVERT));
            close_panel(dpy, panel);
            show_bubble_text(dpy, vinfo, cmap, root, bubble, "Dönüştürme başladı…".into(), cur_mon);
        }
        Act::ConvertStop => {
            shelf.work = None;
        }
        Act::Phone => {
            phone.open(MSG_PHONE, vec![]);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Phone, Anchor::Right(cur_mon), false);
        }
        Act::PhoneSend => {
            let paths = shelf.paths();
            phone.open(MSG_PHONE, paths);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Phone, Anchor::Right(cur_mon), false);
        }
        Act::Keep(path) => {
            shelf.put(vec![path]);
            for b in bars.iter_mut() {
                b.wins[TOOLS].dirty = true;
            }
            show_bubble_text(dpy, vinfo, cmap, root, bubble, "Rafa eklendi".into(), cur_mon);
        }
        Act::Trash(path) => {
            let _ = trash_tx.send(trash::Job::Delete(path));
        }
        Act::TrashUndo => {
            let _ = trash_tx.send(trash::Job::Undo);
        }
        Act::Preview3D(path) => {
            model.open(path, MSG_MODEL);
            open_panel(dpy, root, vinfo, cmap, panel, PanelKind::Model, Anchor::Center(cur_mon), false);
        }
    }
}
