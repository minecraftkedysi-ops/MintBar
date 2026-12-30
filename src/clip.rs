//! Pano geçmişi: son kopyalanan 40 yazı. Yalnız bellekte durur, diske yazılmaz; MintBar kapanınca silinir.
//! Şifre yöneticilerinden kopyalananlar geçmişe alınmaz.
use crate::shell;
use crate::sys::*;
use std::ffi::{c_int, c_uchar, c_ulong, c_void};
use std::sync::Mutex;
use std::time::Duration;

static HISTORY: Mutex<Vec<String>> = Mutex::new(Vec::new());
static OWNED_TEXT: Mutex<String> = Mutex::new(String::new());

const KEEP: usize = 40;
const LONGEST: usize = 100_000;
const SECRET: [&str; 4] = ["pass", "bitwarden", "dashlane", "keepass"];

pub fn history() -> Vec<String> {
    HISTORY.lock().unwrap().clone()
}

pub fn forget(s: &str) {
    HISTORY.lock().unwrap().retain(|o| o != s);
}

pub fn clear() {
    HISTORY.lock().unwrap().clear();
}

pub fn remember(s: String) {
    if s.trim().is_empty() || s.len() > LONGEST {
        return;
    }
    let mut all = HISTORY.lock().unwrap();
    all.retain(|o| *o != s);
    all.insert(0, s);
    all.truncate(KEEP);
}

/// X11 panosuna yazar (sahipliği üstlenir ve SelectionRequest olaylarına cevap verir).
pub fn copy(dpy: *mut Display, owner: Window, s: &str) {
    *OWNED_TEXT.lock().unwrap() = s.to_string();
    let clip = intern(dpy, "CLIPBOARD");
    unsafe {
        XSetSelectionOwner(dpy, clip, owner, CurrentTime);
        XFlush(dpy);
    }
    remember(s.to_string());
}

/// Ana döngüde gelen `SelectionRequest` olayına panodaki metni verir.
pub fn handle_selection_request(dpy: *mut Display, req: &XSelectionRequestEvent) {
    let utf8 = intern(dpy, "UTF8_STRING");
    let targets = intern(dpy, "TARGETS");
    let text = OWNED_TEXT.lock().unwrap().clone();

    let prop = if req.property == 0 { req.target } else { req.property };
    let mut ev: XEvent = unsafe { std::mem::zeroed() };
    ev.selection = XSelectionEvent {
        type_: SelectionNotify,
        serial: 0,
        send_event: 1,
        display: dpy,
        requestor: req.requestor,
        selection: req.selection,
        target: req.target,
        property: prop,
        time: req.time,
    };

    if req.target == targets {
        let supported = [targets, utf8, XA_STRING];
        unsafe {
            XChangeProperty(
                dpy,
                req.requestor,
                prop,
                XA_ATOM,
                32,
                PropModeReplace,
                supported.as_ptr() as *const c_uchar,
                supported.len() as c_int,
            );
        }
    } else if req.target == utf8 || req.target == XA_STRING {
        let bytes = text.as_bytes();
        unsafe {
            XChangeProperty(
                dpy,
                req.requestor,
                prop,
                req.target,
                8,
                PropModeReplace,
                bytes.as_ptr(),
                bytes.len() as c_int,
            );
        }
    } else {
        ev.selection.property = 0;
    }

    unsafe {
        XSendEvent(dpy, req.requestor, 0, 0, &mut ev);
        XFlush(dpy);
    }
}

/// Arka plan X11 bağlantısıyla pano değişikliklerini dinler.
pub fn listen() {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(|| unsafe {
        let dpy = XOpenDisplay(std::ptr::null());
        if dpy.is_null() {
            return;
        }
        let screen = XDefaultScreen(dpy);
        let root = XRootWindow(dpy, screen);
        let mut attr: XSetWindowAttributes = std::mem::zeroed();
        let win = XCreateWindow(dpy, root, 0, 0, 1, 1, 0, 0, InputOutput, std::ptr::null_mut(), 0, &mut attr);
        let clip = intern(dpy, "CLIPBOARD");
        let utf8 = intern(dpy, "UTF8_STRING");
        let prop = intern(dpy, "MINTBAR_CLIP");

        let (mut ev_base, mut err_base) = (0, 0);
        if XFixesQueryExtension(dpy, &mut ev_base, &mut err_base) != 0 {
            XFixesSelectSelectionInput(dpy, win, clip, XFixesSetSelectionOwnerNotifyMask);
        }

        let mut last_owner = 0 as Window;
        loop {
            while XPending(dpy) > 0 {
                let mut ev: XEvent = std::mem::zeroed();
                XNextEvent(dpy, &mut ev);
                if ev.type_ == ev_base {
                    let owner = XGetSelectionOwner(dpy, clip);
                    if owner != 0 && !is_secret_owner(dpy, owner) {
                        last_owner = owner;
                        XConvertSelection(dpy, clip, utf8, prop, win, CurrentTime);
                        XFlush(dpy);
                    }
                } else if ev.type_ == SelectionNotify && ev.selection.property != 0 {
                    if let Some(s) = read_prop(dpy, win, prop) {
                        remember(s);
                    }
                }
            }
            // XFixes çalışmıyorsa hafifçe sahip değişimini izle
            let owner = XGetSelectionOwner(dpy, clip);
            if owner != 0 && owner != last_owner {
                last_owner = owner;
                if !is_secret_owner(dpy, owner) {
                    XConvertSelection(dpy, clip, utf8, prop, win, CurrentTime);
                    XFlush(dpy);
                }
            }
            std::thread::sleep(Duration::from_millis(350));
        }
    });
}

fn is_secret_owner(dpy: *mut Display, owner: Window) -> bool {
    let cls = shell::window_class(dpy, owner);
    let pid = shell::window_pid(dpy, owner);
    let proc = shell::process_name(pid).unwrap_or_default();
    SECRET.iter().any(|s| cls.contains(s) || proc.contains(s))
}

unsafe fn read_prop(dpy: *mut Display, win: Window, prop: Atom) -> Option<String> {
    let mut actual_type: Atom = 0;
    let mut actual_fmt: c_int = 0;
    let mut nitems: c_ulong = 0;
    let mut bytes_after: c_ulong = 0;
    let mut data: *mut c_uchar = std::ptr::null_mut();
    let st = XGetWindowProperty(
        dpy,
        win,
        prop,
        0,
        (LONGEST / 4) as i64,
        1, // delete after read
        0,
        &mut actual_type,
        &mut actual_fmt,
        &mut nitems,
        &mut bytes_after,
        &mut data,
    );
    if st != 0 || data.is_null() || nitems == 0 || actual_fmt != 8 {
        if !data.is_null() {
            XFree(data as *mut c_void);
        }
        return None;
    }
    let slice = std::slice::from_raw_parts(data, nitems as usize);
    let s = String::from_utf8_lossy(slice).into_owned();
    XFree(data as *mut c_void);
    Some(s)
}
