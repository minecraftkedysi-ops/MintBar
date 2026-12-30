//! Linux Mint / X11 / EWMH masaüstü entegrasyonu: pencereler, monitörler, ayarlar, sabitler ve uygulama başlatma.
use crate::image::{self, Pixels};
use crate::sys::*;
use crate::theme::{ACCENTS, SHAPES, THEMES};
use std::collections::HashMap;
use std::ffi::{c_int, c_long, c_uchar, c_ulong, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub struct Monitor {
    pub id: usize,
    pub area: IRect,
    pub work: IRect,
    pub scale: f32,
    pub primary: bool,
}

#[derive(Clone, Debug)]
pub struct AppWindow {
    pub hwnd: Window,
    pub key: String,
    pub title: String,
    pub wm_class: String,
    pub pid: u32,
}

#[derive(Clone, Debug)]
pub struct Pin {
    pub name: String,
    pub link: String, // .desktop yolu veya komut
    pub key: String,  // küçük harf sınıf/komut eşleştirme anahtarı
    pub icon: String, // simge adı veya yolu
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub size: f32,
    pub height: f32,
    pub grow: f32,
    pub opacity: f32,
    pub theme: u8,
    pub shape: u8,
    pub accent: u8,
    pub smart: bool,
    pub toasts: bool,
}

impl Look {
    pub const DEFAULT: Look = Look {
        size: 0.95,
        height: 46.0,
        grow: 0.75,
        opacity: 0.93,
        theme: 0,
        shape: 0,
        accent: 1, // Linux Mint yeşili
        smart: false,
        toasts: true,
    };

    pub fn load() -> Look {
        let mut l = Look::DEFAULT;
        if let Some(s) = read_setting("Gorunum") {
            let p: Vec<&str> = s.split(',').collect();
            if let Some(v) = p.first().and_then(|s| s.parse::<f32>().ok()) {
                l.size = v.clamp(0.7, 1.35);
            }
            if let Some(v) = p.get(1).and_then(|s| s.parse::<f32>().ok()) {
                l.height = v.clamp(38.0, 62.0);
            }
            if let Some(v) = p.get(2).and_then(|s| s.parse::<f32>().ok()) {
                l.grow = v.clamp(0.0, 1.2);
            }
            if let Some(v) = p.get(3).and_then(|s| s.parse::<f32>().ok()) {
                l.opacity = v.clamp(0.45, 1.0);
            }
            if let Some(v) = p.get(4).and_then(|s| s.parse::<u8>().ok()) {
                l.theme = v.min((THEMES.len() - 1) as u8);
            }
            if let Some(v) = p.get(5).and_then(|s| s.parse::<u8>().ok()) {
                l.shape = v.min((SHAPES.len() - 1) as u8);
            }
            if let Some(v) = p.get(6).and_then(|s| s.parse::<u8>().ok()) {
                l.accent = v.min((ACCENTS - 1) as u8);
            }
            if let Some(v) = p.get(7) {
                l.smart = *v == "1";
            }
            if let Some(v) = p.get(8) {
                l.toasts = *v != "0";
            }
        }
        l
    }

    pub fn save(&self) {
        let s = format!(
            "{:.2},{:.0},{:.2},{:.2},{},{},{},{},{}",
            self.size,
            self.height,
            self.grow,
            self.opacity,
            self.theme,
            self.shape,
            self.accent,
            self.smart as u8,
            self.toasts as u8
        );
        write_setting("Gorunum", &s);
    }
}

// ---- Dizinler ve ayarlar ----

pub fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".config"));
    let dir = base.join("mintbar");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".cache"));
    let dir = base.join("mintbar");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn downloads_dir() -> PathBuf {
    if let Ok(out) = Command::new("xdg-user-dir").arg("DOWNLOAD").output() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() && Path::new(&s).is_dir() {
            return PathBuf::from(s);
        }
    }
    for name in ["İndirilenler", "Downloads"] {
        let p = home_dir().join(name);
        if p.is_dir() {
            return p;
        }
    }
    home_dir()
}

static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

fn settings_path() -> PathBuf {
    config_dir().join("settings.conf")
}

fn load_all_settings() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = fs::read_to_string(settings_path()) else { return map };
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.to_string(), v.replace("\\n", "\n").replace("\\\\", "\\"));
        }
    }
    map
}

pub fn read_setting(key: &str) -> Option<String> {
    let _g = SETTINGS_LOCK.lock().unwrap();
    load_all_settings().remove(key)
}

pub fn write_setting(key: &str, value: &str) {
    let _g = SETTINGS_LOCK.lock().unwrap();
    let mut map = load_all_settings();
    map.insert(key.to_string(), value.to_string());
    let mut keys: Vec<_> = map.keys().cloned().collect();
    keys.sort();
    let mut out = String::new();
    for k in keys {
        let esc = map[&k].replace('\\', "\\\\").replace('\n', "\\n");
        out.push_str(&format!("{k}={esc}\n"));
    }
    let tmp = config_dir().join("settings.conf.tmp");
    if fs::write(&tmp, out).is_ok() {
        let _ = fs::rename(&tmp, settings_path());
    }
}

// ---- Başlangıçta otomatik açılma ----

fn autostart_file() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".config"));
    base.join("autostart").join("mintbar.desktop")
}

pub fn autostart() -> bool {
    autostart_file().is_file()
}

pub fn set_autostart(on: bool) {
    let path = autostart_file();
    if !on {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "mintbar".into());
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=MintBar\nComment=Linux Mint için yüzen adalar görev çubuğu\nExec=\"{exe}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    );
    let _ = fs::write(path, body);
}

// ---- Sabitlenen uygulamalar ----

pub fn pins() -> Vec<Pin> {
    if let Some(text) = read_setting("Sabitler") {
        let list: Vec<Pin> = text
            .lines()
            .filter_map(|l| {
                let mut parts = l.split('\t');
                let name = parts.next()?.to_string();
                let link = parts.next()?.to_string();
                let key = parts.next()?.to_string();
                let icon = parts.next().unwrap_or("").to_string();
                Some(Pin { name, link, key, icon })
            })
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    default_mint_pins()
}

pub fn save_pins(pins: &[Pin]) {
    let lines: Vec<String> = pins
        .iter()
        .map(|p| format!("{}\t{}\t{}\t{}", p.name, p.link, p.key, p.icon))
        .collect();
    write_setting("Sabitler", &lines.join("\n"));
}

fn default_mint_pins() -> Vec<Pin> {
    let candidates = [
        ("Dosyalar", "nemo.desktop", "nemo", "system-file-manager"),
        ("Firefox", "firefox.desktop", "firefox", "firefox"),
        ("Uçbirim", "org.gnome.Terminal.desktop", "gnome-terminal", "utilities-terminal"),
    ];
    let mut out = vec![];
    for (name, desktop, key, icon) in candidates {
        let path = format!("/usr/share/applications/{desktop}");
        if Path::new(&path).is_file() {
            out.push(Pin { name: name.into(), link: path, key: key.into(), icon: icon.into() });
        }
    }
    if out.is_empty() {
        out.push(Pin {
            name: "Dosyalar".into(),
            link: "nemo".into(),
            key: "nemo".into(),
            icon: "system-file-manager".into(),
        });
    }
    out
}

// ---- Monitörler ----

fn desktop_scale() -> f32 {
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.cinnamon.desktop.interface", "scaling-factor"])
        .output()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(n) = s.split_whitespace().last().and_then(|v| v.parse::<u32>().ok()) {
            if n >= 2 {
                return n as f32;
            }
        }
    }
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.cinnamon.desktop.interface", "text-scaling-factor"])
        .output()
    {
        if let Ok(v) = String::from_utf8_lossy(&out.stdout).trim().parse::<f32>() {
            if (0.75..=2.5).contains(&v) {
                return v;
            }
        }
    }
    1.0
}

pub fn monitors(dpy: *mut Display, root: Window) -> Vec<Monitor> {
    let scale = desktop_scale();
    let mut count: c_int = 0;
    let raw = unsafe { XRRGetMonitors(dpy, root, 1, &mut count) };
    let mut list = vec![];
    if !raw.is_null() && count > 0 {
        let slice = unsafe { std::slice::from_raw_parts(raw, count as usize) };
        for (i, m) in slice.iter().enumerate() {
            let area = IRect { left: m.x, top: m.y, right: m.x + m.width, bottom: m.y + m.height };
            list.push(Monitor { id: i, area, work: area, scale, primary: m.primary != 0 });
        }
        unsafe { XRRFreeMonitors(raw) };
    }
    if list.is_empty() {
        let screen = unsafe { XDefaultScreen(dpy) };
        let w = unsafe { XDisplayWidth(dpy, screen) };
        let h = unsafe { XDisplayHeight(dpy, screen) };
        let area = IRect { left: 0, top: 0, right: w.max(800), bottom: h.max(600) };
        list.push(Monitor { id: 0, area, work: area, scale, primary: true });
    }
    list
}

// ---- X11 / EWMH pencere yönetimi ----

fn get_prop_u64(dpy: *mut Display, win: Window, atom: Atom) -> Vec<u64> {
    let mut actual_type: Atom = 0;
    let mut actual_fmt: c_int = 0;
    let mut nitems: c_ulong = 0;
    let mut bytes_after: c_ulong = 0;
    let mut prop: *mut c_uchar = std::ptr::null_mut();
    let status = unsafe {
        XGetWindowProperty(
            dpy,
            win,
            atom,
            0,
            65536,
            0,
            0, // AnyPropertyType
            &mut actual_type,
            &mut actual_fmt,
            &mut nitems,
            &mut bytes_after,
            &mut prop,
        )
    };
    if status != 0 || prop.is_null() || nitems == 0 {
        if !prop.is_null() {
            unsafe { XFree(prop as *mut c_void) };
        }
        return vec![];
    }
    let out = match actual_fmt {
        32 => unsafe { std::slice::from_raw_parts(prop as *const c_ulong, nitems as usize).iter().map(|&v| v as u64).collect() },
        16 => unsafe { std::slice::from_raw_parts(prop as *const u16, nitems as usize).iter().map(|&v| v as u64).collect() },
        8 => unsafe { std::slice::from_raw_parts(prop, nitems as usize).iter().map(|&v| v as u64).collect() },
        _ => vec![],
    };
    unsafe { XFree(prop as *mut c_void) };
    out
}

fn get_prop_string(dpy: *mut Display, win: Window, atom: Atom) -> Option<String> {
    let mut actual_type: Atom = 0;
    let mut actual_fmt: c_int = 0;
    let mut nitems: c_ulong = 0;
    let mut bytes_after: c_ulong = 0;
    let mut prop: *mut c_uchar = std::ptr::null_mut();
    let status = unsafe {
        XGetWindowProperty(
            dpy,
            win,
            atom,
            0,
            4096,
            0,
            0,
            &mut actual_type,
            &mut actual_fmt,
            &mut nitems,
            &mut bytes_after,
            &mut prop,
        )
    };
    if status != 0 || prop.is_null() || nitems == 0 {
        if !prop.is_null() {
            unsafe { XFree(prop as *mut c_void) };
        }
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(prop, nitems as usize) };
    let text = String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string();
    unsafe { XFree(prop as *mut c_void) };
    (!text.is_empty()).then_some(text)
}

pub fn window_title(dpy: *mut Display, win: Window) -> String {
    let net_name = intern(dpy, "_NET_WM_NAME");
    if let Some(s) = get_prop_string(dpy, win, net_name) {
        return s;
    }
    let mut name: *mut std::ffi::c_char = std::ptr::null_mut();
    unsafe {
        if XFetchName(dpy, win, &mut name) != 0 && !name.is_null() {
            let s = cstr_to_string(name);
            XFree(name as *mut c_void);
            return s;
        }
    }
    String::new()
}

pub fn window_class(dpy: *mut Display, win: Window) -> String {
    let mut hint = XClassHint { res_name: std::ptr::null_mut(), res_class: std::ptr::null_mut() };
    unsafe {
        if XGetClassHint(dpy, win, &mut hint) != 0 {
            let cls = cstr_to_string(hint.res_class);
            let res = cstr_to_string(hint.res_name);
            if !hint.res_name.is_null() {
                XFree(hint.res_name as *mut c_void);
            }
            if !hint.res_class.is_null() {
                XFree(hint.res_class as *mut c_void);
            }
            if !cls.is_empty() {
                return cls.to_lowercase();
            }
            return res.to_lowercase();
        }
    }
    String::new()
}

pub fn window_pid(dpy: *mut Display, win: Window) -> u32 {
    let atom = intern(dpy, "_NET_WM_PID");
    get_prop_u64(dpy, win, atom).first().copied().unwrap_or(0) as u32
}

pub fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    if let Ok(p) = fs::read_link(format!("/proc/{pid}/exe")) {
        if let Some(n) = p.file_name().and_then(|f| f.to_str()) {
            return Some(n.to_lowercase());
        }
    }
    fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_lowercase())
}

pub fn window_rect(dpy: *mut Display, root: Window, win: Window) -> Option<IRect> {
    let mut attr: XWindowAttributes = unsafe { std::mem::zeroed() };
    if unsafe { XGetWindowAttributes(dpy, win, &mut attr) } == 0 {
        return None;
    }
    let (mut rx, mut ry, mut child) = (0, 0, 0);
    unsafe { XTranslateCoordinates(dpy, win, root, 0, 0, &mut rx, &mut ry, &mut child) };
    Some(IRect { left: rx, top: ry, right: rx + attr.width, bottom: ry + attr.height })
}

pub fn is_minimized(dpy: *mut Display, win: Window) -> bool {
    let state = intern(dpy, "_NET_WM_STATE");
    let hidden = intern(dpy, "_NET_WM_STATE_HIDDEN");
    get_prop_u64(dpy, win, state).contains(&(hidden as u64))
}

pub fn active_window(dpy: *mut Display, root: Window) -> Window {
    let atom = intern(dpy, "_NET_ACTIVE_WINDOW");
    get_prop_u64(dpy, root, atom).first().copied().unwrap_or(0) as Window
}

pub fn app_windows(dpy: *mut Display, root: Window, own: &[Window]) -> Vec<AppWindow> {
    let list_atom = intern(dpy, "_NET_CLIENT_LIST_STACKING");
    let fallback_atom = intern(dpy, "_NET_CLIENT_LIST");
    let mut wins = get_prop_u64(dpy, root, list_atom);
    if wins.is_empty() {
        wins = get_prop_u64(dpy, root, fallback_atom);
    }
    wins.reverse(); // en öndeki başta

    let state_atom = intern(dpy, "_NET_WM_STATE");
    let skip_tb = intern(dpy, "_NET_WM_STATE_SKIP_TASKBAR") as u64;
    let type_atom = intern(dpy, "_NET_WM_WINDOW_TYPE");
    let type_dock = intern(dpy, "_NET_WM_WINDOW_TYPE_DOCK") as u64;
    let type_desk = intern(dpy, "_NET_WM_WINDOW_TYPE_DESKTOP") as u64;
    let type_splash = intern(dpy, "_NET_WM_WINDOW_TYPE_SPLASH") as u64;
    let my_pid = std::process::id();

    let mut out = vec![];
    for raw in wins {
        let w = raw as Window;
        if w == 0 || own.contains(&w) {
            continue;
        }
        let pid = window_pid(dpy, w);
        if pid == my_pid {
            continue;
        }
        let states = get_prop_u64(dpy, w, state_atom);
        if states.contains(&skip_tb) {
            continue;
        }
        let types = get_prop_u64(dpy, w, type_atom);
        if types.iter().any(|t| *t == type_dock || *t == type_desk || *t == type_splash) {
            continue;
        }
        let wm_class = window_class(dpy, w);
        if matches!(wm_class.as_str(), "nemo-desktop" | "cinnamon" | "mintbar" | "desktop_window") {
            continue;
        }
        let title = window_title(dpy, w);
        let key = if !wm_class.is_empty() {
            normalize_key(&wm_class)
        } else if let Some(p) = process_name(pid) {
            normalize_key(&p)
        } else {
            format!("win-{w}")
        };
        out.push(AppWindow { hwnd: w, key, title, wm_class, pid });
    }
    out
}

pub fn normalize_key(raw: &str) -> String {
    let s = raw.trim().to_lowercase();
    let s = s.strip_suffix(".desktop").unwrap_or(&s);
    match s {
        "org.gnome.terminal" | "gnome-terminal-server" => "gnome-terminal".into(),
        "navigator" | "firefox-esr" | "firefox_firefox" => "firefox".into(),
        "google-chrome" | "chromium-browser" => "chrome".into(),
        "code" | "code-oss" | "vscodium" => "code".into(),
        _ => s.rsplit('/').next().unwrap_or(s).to_string(),
    }
}

/// `_NET_WM_ICON` içinden en uygun boyuttaki simgeyi premultiplied BGRA32 olarak okur.
pub fn window_icon(dpy: *mut Display, win: Window, want: u32) -> Option<Pixels> {
    let atom = intern(dpy, "_NET_WM_ICON");
    let data = get_prop_u64(dpy, win, atom);
    if data.len() < 3 {
        return None;
    }
    let mut i = 0;
    let mut best: Option<(usize, u32, u32, i32)> = None;
    while i + 2 <= data.len() {
        let w = data[i] as u32;
        let h = data[i + 1] as u32;
        let count = (w as usize).saturating_mul(h as usize);
        if w == 0 || h == 0 || w > 512 || h > 512 || i + 2 + count > data.len() {
            break;
        }
        let diff = (w as i32 - want as i32).abs();
        if best.is_none_or(|b| diff < b.3) {
            best = Some((i + 2, w, h, diff));
        }
        i += 2 + count;
    }
    let (start, w, h, _) = best?;
    let mut out = vec![0u8; (w * h * 4) as usize];
    for (idx, &argb) in data[start..start + (w * h) as usize].iter().enumerate() {
        let a = ((argb >> 24) & 0xFF) as u16;
        let r = ((argb >> 16) & 0xFF) as u16;
        let g = ((argb >> 8) & 0xFF) as u16;
        let b = (argb & 0xFF) as u16;
        out[idx * 4] = ((b * a + 127) / 255) as u8;
        out[idx * 4 + 1] = ((g * a + 127) / 255) as u8;
        out[idx * 4 + 2] = ((r * a + 127) / 255) as u8;
        out[idx * 4 + 3] = a as u8;
    }
    Some((out, w, h))
}

pub fn focus_window(dpy: *mut Display, root: Window, win: Window) {
    let mut ev: XEvent = unsafe { std::mem::zeroed() };
    ev.client_message = XClientMessageEvent {
        type_: ClientMessage,
        serial: 0,
        send_event: 1,
        display: dpy,
        window: win,
        message_type: intern(dpy, "_NET_ACTIVE_WINDOW"),
        format: 32,
        data: [2, CurrentTime as c_long, 0, 0, 0],
    };
    unsafe {
        XSendEvent(dpy, root, 0, SubstructureRedirectMask | SubstructureNotifyMask, &mut ev);
        XMapRaised(dpy, win);
        XFlush(dpy);
    }
}

pub fn minimize_window(dpy: *mut Display, win: Window) {
    unsafe {
        let screen = XDefaultScreen(dpy);
        XIconifyWindow(dpy, win, screen);
        XFlush(dpy);
    }
}

pub fn close_window(dpy: *mut Display, root: Window, win: Window) {
    let mut ev: XEvent = unsafe { std::mem::zeroed() };
    ev.client_message = XClientMessageEvent {
        type_: ClientMessage,
        serial: 0,
        send_event: 1,
        display: dpy,
        window: win,
        message_type: intern(dpy, "_NET_CLOSE_WINDOW"),
        format: 32,
        data: [CurrentTime as c_long, 2, 0, 0, 0],
    };
    unsafe {
        XSendEvent(dpy, root, 0, SubstructureRedirectMask | SubstructureNotifyMask, &mut ev);
        XFlush(dpy);
    }
}

pub fn move_to_next_screen(dpy: *mut Display, root: Window, win: Window, screens: &[Monitor]) {
    if screens.len() < 2 {
        return;
    }
    let Some(r) = window_rect(dpy, root, win) else { return };
    let center = Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let cur = screens.iter().position(|s| s.area.contains(center)).unwrap_or(0);
    let next = &screens[(cur + 1) % screens.len()];
    let w = r.width().min(next.area.width() - 40).max(200);
    let h = r.height().min(next.area.height() - 60).max(150);
    let x = next.area.left + (next.area.width() - w) / 2;
    let y = next.area.top + (next.area.height() - h) / 2;
    unsafe {
        XMoveResizeWindow(dpy, win, x, y, w as u32, h as u32);
        XFlush(dpy);
    }
    focus_window(dpy, root, win);
}

pub fn cursor_pos(dpy: *mut Display, root: Window) -> Point {
    let (mut rr, mut cr, mut rx, mut ry, mut wx, mut wy, mut mask) = (0, 0, 0, 0, 0, 0, 0);
    unsafe { XQueryPointer(dpy, root, &mut rr, &mut cr, &mut rx, &mut ry, &mut wx, &mut wy, &mut mask) };
    Point { x: rx, y: ry }
}

// ---- Uygulama / dosya başlatma ve güç ----

pub fn launch(link: &str) {
    if link.is_empty() {
        return;
    }
    if link.ends_with(".desktop") && Path::new(link).is_file() {
        if let Some(cmd) = desktop_exec(link) {
            spawn_shell(&cmd);
            return;
        }
    }
    if Path::new(link).exists() && !is_executable(link) {
        open_path(link);
        return;
    }
    spawn_shell(link);
}

fn is_executable(path: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

pub fn desktop_exec(path: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(raw) = l.strip_prefix("Exec=") {
            // %f, %F, %u, %U, %i, %c, %k alan kodlarını temizle
            let cleaned: Vec<&str> = raw
                .split_whitespace()
                .filter(|t| !matches!(*t, "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%i" | "%c" | "%k" | "%v" | "%m"))
                .collect();
            if !cleaned.is_empty() {
                return Some(cleaned.join(" "));
            }
        }
    }
    None
}

pub fn spawn_shell(cmd: &str) {
    let _ = Command::new("sh")
        .args(["-c", &format!("nohup {cmd} >/dev/null 2>&1 &")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn open_path(path: &str) {
    let _ = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn open_folder(dir: &str) {
    let target = if dir.is_empty() { home_dir().to_string_lossy().into_owned() } else { dir.to_string() };
    let fm = if Command::new("nemo").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
        "nemo"
    } else {
        "xdg-open"
    };
    let _ = Command::new(fm).arg(&target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

pub fn open_code(dir: &str) {
    let _ = Command::new("code").arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

pub fn open_settings() {
    spawn_shell("cinnamon-settings");
}

pub fn power_lock() {
    spawn_shell("cinnamon-screensaver-command -l || loginctl lock-session");
}

pub fn power_sleep() {
    spawn_shell("systemctl suspend");
}

pub fn power_restart() {
    spawn_shell("systemctl reboot");
}

pub fn power_shutdown() {
    spawn_shell("systemctl poweroff");
}

pub fn thumbnail(path: &str, size: u32) -> Option<Pixels> {
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "svg" | "ico") {
        return image::from_file(path, size);
    }
    if Path::new(path).is_dir() {
        return image::icon_pixels("folder", size);
    }
    let icon = match ext.as_str() {
        "pdf" => "application-pdf",
        "zip" | "tar" | "gz" | "xz" | "7z" | "rar" => "package-x-generic",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus" => "audio-x-generic",
        "mp4" | "mkv" | "webm" | "avi" | "mov" => "video-x-generic",
        "doc" | "docx" | "odt" | "txt" | "md" => "text-x-generic",
        "xls" | "xlsx" | "ods" | "csv" => "x-office-spreadsheet",
        "ppt" | "pptx" | "odp" => "x-office-presentation",
        _ => "text-x-generic",
    };
    image::icon_pixels(icon, size)
}
