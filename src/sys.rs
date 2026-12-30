//! Linux (X11 / Xrandr / Xfixes / Xrender / Cairo / PangoCairo / GdkPixbuf / libc) düşük seviye bağlantıları.
#![allow(dead_code, non_camel_case_types, non_upper_case_globals)]

use std::ffi::{c_char, c_double, c_int, c_long, c_short, c_uchar, c_uint, c_ulong, c_void, CStr, CString};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::Mutex;

pub type Window = c_ulong;
pub type Drawable = c_ulong;
pub type Pixmap = c_ulong;
pub type Colormap = c_ulong;
pub type Atom = c_ulong;
pub type VisualID = c_ulong;
pub type Time = c_ulong;
pub type KeySym = c_ulong;
pub type KeyCode = c_uchar;
pub type Cursor = c_ulong;

pub enum Display {}
pub enum Visual {}
pub enum cairo_surface_t {}
pub enum cairo_t {}
pub enum cairo_pattern_t {}
pub enum PangoLayout {}
pub enum PangoFontDescription {}
pub enum GdkPixbuf {}
pub enum GError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl IRect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
}

// ---- Yerel zaman ----

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,   // 1..=12
    pub day: u32,     // 1..=31
    pub weekday: u32, // 0: Pazar .. 6: Cumartesi
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[repr(C)]
#[derive(Default)]
struct Tm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: *const c_char,
}

pub fn local_time() -> LocalTime {
    unsafe {
        let mut t: c_long = 0;
        time(&mut t);
        let mut out = Tm::default();
        localtime_r(&t, &mut out);
        LocalTime {
            year: out.tm_year + 1900,
            month: (out.tm_mon + 1).clamp(1, 12) as u32,
            day: out.tm_mday.clamp(1, 31) as u32,
            weekday: out.tm_wday.clamp(0, 6) as u32,
            hour: out.tm_hour.clamp(0, 23) as u32,
            minute: out.tm_min.clamp(0, 59) as u32,
            second: out.tm_sec.clamp(0, 59) as u32,
        }
    }
}

// ---- Arka plan uyandırma kanalı (PostMessageW yerine) ----

static WAKE_RD: AtomicI32 = AtomicI32::new(-1);
static WAKE_WR: AtomicI32 = AtomicI32::new(-1);
static WAKE_QUEUE: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

pub fn init_wake() -> i32 {
    let cur = WAKE_RD.load(Relaxed);
    if cur >= 0 {
        return cur;
    }
    let mut fds = [-1i32; 2];
    unsafe {
        if pipe(fds.as_mut_ptr()) == 0 {
            for fd in fds {
                let flags = fcntl(fd, F_GETFL, 0);
                if flags >= 0 {
                    fcntl(fd, F_SETFL, flags | O_NONBLOCK);
                }
                let fdflags = fcntl(fd, F_GETFD, 0);
                if fdflags >= 0 {
                    fcntl(fd, F_SETFD, fdflags | FD_CLOEXEC);
                }
            }
            WAKE_RD.store(fds[0], Relaxed);
            WAKE_WR.store(fds[1], Relaxed);
        }
    }
    fds[0]
}

pub fn notify(msg: u32, value: usize) {
    WAKE_QUEUE.lock().unwrap().push((msg, value));
    let fd = WAKE_WR.load(Relaxed);
    if fd >= 0 {
        let b = 1u8;
        unsafe {
            let _ = write(fd, &b as *const u8 as *const c_void, 1);
        }
    }
}

pub fn drain_notifications() -> Vec<(u32, usize)> {
    let fd = WAKE_RD.load(Relaxed);
    if fd >= 0 {
        let mut buf = [0u8; 64];
        unsafe {
            while read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) > 0 {}
        }
    }
    std::mem::take(&mut *WAKE_QUEUE.lock().unwrap())
}

// ---- libc ----

pub const POLLIN: c_short = 1;
const F_GETFD: c_int = 1;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0o4000;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PollFd {
    pub fd: c_int,
    pub events: c_short,
    pub revents: c_short,
}

#[repr(C)]
pub struct StatVfs {
    pub f_bsize: c_ulong,
    pub f_frsize: c_ulong,
    pub f_blocks: c_ulong,
    pub f_bfree: c_ulong,
    pub f_bavail: c_ulong,
    pub f_files: c_ulong,
    pub f_ffree: c_ulong,
    pub f_favail: c_ulong,
    pub f_fsid: c_ulong,
    pub f_flag: c_ulong,
    pub f_namemax: c_ulong,
    pub __f_spare: [c_int; 6],
}

pub fn disk_free_bytes(path: &str) -> Option<u64> {
    let c = CString::new(path).ok()?;
    let mut s: StatVfs = unsafe { std::mem::zeroed() };
    if unsafe { statvfs(c.as_ptr(), &mut s) } == 0 {
        Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
    } else {
        None
    }
}

pub fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe { kill(pid as c_int, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(1) }
}

pub fn kill_group(pgid: i32) {
    if pgid > 0 {
        unsafe {
            let _ = kill(-pgid, 15); // SIGTERM
        }
    }
}

extern "C" {
    fn time(t: *mut c_long) -> c_long;
    fn localtime_r(timep: *const c_long, result: *mut Tm) -> *mut Tm;
    fn pipe(fds: *mut c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    fn statvfs(path: *const c_char, buf: *mut StatVfs) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    pub fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    pub fn nice(inc: c_int) -> c_int;
}

// ---- X11 sabitleri ve yapıları ----

pub const KeyPress: c_int = 2;
pub const KeyRelease: c_int = 3;
pub const ButtonPress: c_int = 4;
pub const ButtonRelease: c_int = 5;
pub const MotionNotify: c_int = 6;
pub const EnterNotify: c_int = 7;
pub const LeaveNotify: c_int = 8;
pub const FocusIn: c_int = 9;
pub const FocusOut: c_int = 10;
pub const Expose: c_int = 12;
pub const ConfigureNotify: c_int = 22;
pub const PropertyNotify: c_int = 28;
pub const SelectionRequest: c_int = 30;
pub const SelectionNotify: c_int = 31;
pub const ClientMessage: c_int = 33;

pub const KeyPressMask: c_long = 1 << 0;
pub const KeyReleaseMask: c_long = 1 << 1;
pub const ButtonPressMask: c_long = 1 << 2;
pub const ButtonReleaseMask: c_long = 1 << 3;
pub const EnterWindowMask: c_long = 1 << 4;
pub const LeaveWindowMask: c_long = 1 << 5;
pub const PointerMotionMask: c_long = 1 << 6;
pub const ExposureMask: c_long = 1 << 15;
pub const StructureNotifyMask: c_long = 1 << 17;
pub const SubstructureRedirectMask: c_long = 1 << 20;
pub const SubstructureNotifyMask: c_long = 1 << 19;
pub const FocusChangeMask: c_long = 1 << 21;
pub const PropertyChangeMask: c_long = 1 << 22;

pub const CWBackPixmap: c_ulong = 1;
pub const CWBackPixel: c_ulong = 2;
pub const CWBorderPixel: c_ulong = 8;
pub const CWOverrideRedirect: c_ulong = 512;
pub const CWEventMask: c_ulong = 2048;
pub const CWColormap: c_ulong = 8192;

pub const InputOutput: c_uint = 1;
pub const TrueColor: c_int = 4;
pub const AllocNone: c_int = 0;
pub const PropModeReplace: c_int = 0;
pub const GrabModeAsync: c_int = 1;
pub const CurrentTime: Time = 0;
pub const RevertToPointerRoot: c_int = 1;
pub const ZPixmap: c_int = 2;
pub const IsViewable: c_int = 2;
pub const XC_crosshair: c_uint = 34;

pub const ShiftMask: c_uint = 1;
pub const LockMask: c_uint = 2;
pub const ControlMask: c_uint = 4;
pub const Mod1Mask: c_uint = 8;
pub const Mod2Mask: c_uint = 16;
pub const Mod4Mask: c_uint = 64;

pub const XA_ATOM: Atom = 4;
pub const XA_CARDINAL: Atom = 6;
pub const XA_STRING: Atom = 31;
pub const XA_WINDOW: Atom = 33;

pub const XK_Escape: KeySym = 0xff1b;
pub const XK_Return: KeySym = 0xff0d;
pub const XK_KP_Enter: KeySym = 0xff8d;
pub const XK_BackSpace: KeySym = 0xff08;
pub const XK_Tab: KeySym = 0xff09;
pub const XK_space: KeySym = 0x0020;
pub const XK_Up: KeySym = 0xff52;
pub const XK_Down: KeySym = 0xff54;
pub const XK_Left: KeySym = 0xff51;
pub const XK_Right: KeySym = 0xff53;
pub const XK_Delete: KeySym = 0xffff;
pub const XK_Super_L: KeySym = 0xffeb;
pub const XK_Super_R: KeySym = 0xffec;
pub const XK_c: KeySym = 0x0063;
pub const XK_C: KeySym = 0x0043;
pub const XK_v: KeySym = 0x0076;
pub const XK_V: KeySym = 0x0056;
pub const XK_z: KeySym = 0x007a;
pub const XK_Z: KeySym = 0x005a;

pub const PictStandardARGB32: c_int = 0;
pub const XFixesSetSelectionOwnerNotifyMask: c_ulong = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub union XEvent {
    pub type_: c_int,
    pub any: XAnyEvent,
    pub key: XKeyEvent,
    pub button: XButtonEvent,
    pub motion: XMotionEvent,
    pub crossing: XCrossingEvent,
    pub property: XPropertyEvent,
    pub selection_request: XSelectionRequestEvent,
    pub selection: XSelectionEvent,
    pub client_message: XClientMessageEvent,
    pub pad: [c_long; 24],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XAnyEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XKeyEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub keycode: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XButtonEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub button: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XMotionEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub is_hint: c_char,
    pub same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XCrossingEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub mode: c_int,
    pub detail: c_int,
    pub same_screen: c_int,
    pub focus: c_int,
    pub state: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XPropertyEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub atom: Atom,
    pub time: Time,
    pub state: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XSelectionRequestEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub owner: Window,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: Time,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XSelectionEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: Time,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XClientMessageEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub message_type: Atom,
    pub format: c_int,
    pub data: [c_long; 5],
}

#[repr(C)]
pub struct XSetWindowAttributes {
    pub background_pixmap: Pixmap,
    pub background_pixel: c_ulong,
    pub border_pixmap: Pixmap,
    pub border_pixel: c_ulong,
    pub bit_gravity: c_int,
    pub win_gravity: c_int,
    pub backing_store: c_int,
    pub backing_planes: c_ulong,
    pub backing_pixel: c_ulong,
    pub save_under: c_int,
    pub event_mask: c_long,
    pub do_not_propagate_mask: c_long,
    pub override_redirect: c_int,
    pub colormap: Colormap,
    pub cursor: Cursor,
}

#[repr(C)]
pub struct XWindowAttributes {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub border_width: c_int,
    pub depth: c_int,
    pub visual: *mut Visual,
    pub root: Window,
    pub class: c_int,
    pub bit_gravity: c_int,
    pub win_gravity: c_int,
    pub backing_store: c_int,
    pub backing_planes: c_ulong,
    pub backing_pixel: c_ulong,
    pub save_under: c_int,
    pub colormap: Colormap,
    pub map_installed: c_int,
    pub map_state: c_int,
    pub all_event_masks: c_long,
    pub your_event_mask: c_long,
    pub do_not_propagate_mask: c_long,
    pub override_redirect: c_int,
    pub screen: *mut c_void,
}

#[repr(C)]
pub struct XVisualInfo {
    pub visual: *mut Visual,
    pub visualid: VisualID,
    pub screen: c_int,
    pub depth: c_int,
    pub class: c_int,
    pub red_mask: c_ulong,
    pub green_mask: c_ulong,
    pub blue_mask: c_ulong,
    pub colormap_size: c_int,
    pub bits_per_rgb: c_int,
}

#[repr(C)]
pub struct XRRMonitorInfo {
    pub name: Atom,
    pub primary: c_int,
    pub automatic: c_int,
    pub noutput: c_int,
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub mwidth: c_int,
    pub mheight: c_int,
    pub outputs: *mut c_ulong,
}

#[repr(C)]
pub struct XRenderDirectFormat {
    pub red: c_short,
    pub red_mask: c_short,
    pub green: c_short,
    pub green_mask: c_short,
    pub blue: c_short,
    pub blue_mask: c_short,
    pub alpha: c_short,
    pub alpha_mask: c_short,
}

#[repr(C)]
pub struct XRenderPictFormat {
    pub id: c_ulong,
    pub type_: c_int,
    pub depth: c_int,
    pub direct: XRenderDirectFormat,
    pub colormap: Colormap,
}

#[repr(C)]
pub struct XImage {
    pub width: c_int,
    pub height: c_int,
    pub xoffset: c_int,
    pub format: c_int,
    pub data: *mut c_char,
    pub byte_order: c_int,
    pub bitmap_unit: c_int,
    pub bitmap_bit_order: c_int,
    pub bitmap_pad: c_int,
    pub depth: c_int,
    pub bytes_per_line: c_int,
    pub bits_per_pixel: c_int,
    pub red_mask: c_ulong,
    pub green_mask: c_ulong,
    pub blue_mask: c_ulong,
    pub obdata: *mut c_char,
    // fonksiyon işaretçileri devam eder; XDestroyImage ile serbest bırakılır
}

#[repr(C)]
pub struct XClassHint {
    pub res_name: *mut c_char,
    pub res_class: *mut c_char,
}

#[repr(C)]
pub struct XErrorEvent {
    pub type_: c_int,
    pub display: *mut Display,
    pub resourceid: c_ulong,
    pub serial: c_ulong,
    pub error_code: c_uchar,
    pub request_code: c_uchar,
    pub minor_code: c_uchar,
}

pub type XErrorHandler = unsafe extern "C" fn(*mut Display, *mut XErrorEvent) -> c_int;

pub unsafe extern "C" fn ignore_x_error(_: *mut Display, _: *mut XErrorEvent) -> c_int {
    0
}

extern "C" {
    pub fn XInitThreads() -> c_int;
    pub fn XSetErrorHandler(handler: Option<XErrorHandler>) -> Option<XErrorHandler>;
    pub fn XOpenDisplay(name: *const c_char) -> *mut Display;
    pub fn XCloseDisplay(display: *mut Display) -> c_int;
    pub fn XDefaultScreen(display: *mut Display) -> c_int;
    pub fn XRootWindow(display: *mut Display, screen: c_int) -> Window;
    pub fn XDisplayWidth(display: *mut Display, screen: c_int) -> c_int;
    pub fn XDisplayHeight(display: *mut Display, screen: c_int) -> c_int;
    pub fn XConnectionNumber(display: *mut Display) -> c_int;
    pub fn XMatchVisualInfo(display: *mut Display, screen: c_int, depth: c_int, class: c_int, info: *mut XVisualInfo) -> c_int;
    pub fn XCreateColormap(display: *mut Display, w: Window, visual: *mut Visual, alloc: c_int) -> Colormap;
    pub fn XCreateWindow(
        display: *mut Display,
        parent: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        border_width: c_uint,
        depth: c_int,
        class: c_uint,
        visual: *mut Visual,
        valuemask: c_ulong,
        attributes: *mut XSetWindowAttributes,
    ) -> Window;
    pub fn XDestroyWindow(display: *mut Display, w: Window) -> c_int;
    pub fn XMapWindow(display: *mut Display, w: Window) -> c_int;
    pub fn XMapRaised(display: *mut Display, w: Window) -> c_int;
    pub fn XUnmapWindow(display: *mut Display, w: Window) -> c_int;
    pub fn XMoveResizeWindow(display: *mut Display, w: Window, x: c_int, y: c_int, width: c_uint, height: c_uint) -> c_int;
    pub fn XMoveWindow(display: *mut Display, w: Window, x: c_int, y: c_int) -> c_int;
    pub fn XRaiseWindow(display: *mut Display, w: Window) -> c_int;
    pub fn XIconifyWindow(display: *mut Display, w: Window, screen: c_int) -> c_int;
    pub fn XSetInputFocus(display: *mut Display, focus: Window, revert_to: c_int, time: Time) -> c_int;
    pub fn XGetInputFocus(display: *mut Display, focus_return: *mut Window, revert_to_return: *mut c_int) -> c_int;
    pub fn XSelectInput(display: *mut Display, w: Window, event_mask: c_long) -> c_int;
    pub fn XPending(display: *mut Display) -> c_int;
    pub fn XNextEvent(display: *mut Display, event: *mut XEvent) -> c_int;
    pub fn XFlush(display: *mut Display) -> c_int;
    pub fn XSync(display: *mut Display, discard: c_int) -> c_int;
    pub fn XInternAtom(display: *mut Display, name: *const c_char, only_if_exists: c_int) -> Atom;
    pub fn XChangeProperty(
        display: *mut Display,
        w: Window,
        property: Atom,
        type_: Atom,
        format: c_int,
        mode: c_int,
        data: *const c_uchar,
        nelements: c_int,
    ) -> c_int;
    pub fn XGetWindowProperty(
        display: *mut Display,
        w: Window,
        property: Atom,
        long_offset: c_long,
        long_length: c_long,
        delete: c_int,
        req_type: Atom,
        actual_type: *mut Atom,
        actual_format: *mut c_int,
        nitems: *mut c_ulong,
        bytes_after: *mut c_ulong,
        prop: *mut *mut c_uchar,
    ) -> c_int;
    pub fn XSendEvent(display: *mut Display, w: Window, propagate: c_int, event_mask: c_long, event: *mut XEvent) -> c_int;
    pub fn XQueryPointer(
        display: *mut Display,
        w: Window,
        root_ret: *mut Window,
        child_ret: *mut Window,
        root_x: *mut c_int,
        root_y: *mut c_int,
        win_x: *mut c_int,
        win_y: *mut c_int,
        mask: *mut c_uint,
    ) -> c_int;
    pub fn XGetWindowAttributes(display: *mut Display, w: Window, attr: *mut XWindowAttributes) -> c_int;
    pub fn XTranslateCoordinates(
        display: *mut Display,
        src_w: Window,
        dest_w: Window,
        src_x: c_int,
        src_y: c_int,
        dest_x: *mut c_int,
        dest_y: *mut c_int,
        child: *mut Window,
    ) -> c_int;
    pub fn XGetClassHint(display: *mut Display, w: Window, class_hints: *mut XClassHint) -> c_int;
    pub fn XFetchName(display: *mut Display, w: Window, window_name: *mut *mut c_char) -> c_int;
    pub fn XFree(data: *mut c_void) -> c_int;
    pub fn XKeysymToKeycode(display: *mut Display, keysym: KeySym) -> KeyCode;
    pub fn XLookupString(
        event: *mut XKeyEvent,
        buffer: *mut c_char,
        bytes_buffer: c_int,
        keysym: *mut KeySym,
        status: *mut c_void,
    ) -> c_int;
    pub fn XGrabKey(
        display: *mut Display,
        keycode: c_int,
        modifiers: c_uint,
        grab_window: Window,
        owner_events: c_int,
        pointer_mode: c_int,
        keyboard_mode: c_int,
    ) -> c_int;
    pub fn XUngrabKey(display: *mut Display, keycode: c_int, modifiers: c_uint, grab_window: Window) -> c_int;
    pub fn XGrabPointer(
        display: *mut Display,
        grab_window: Window,
        owner_events: c_int,
        event_mask: c_uint,
        pointer_mode: c_int,
        keyboard_mode: c_int,
        confine_to: Window,
        cursor: Cursor,
        time: Time,
    ) -> c_int;
    pub fn XUngrabPointer(display: *mut Display, time: Time) -> c_int;
    pub fn XCreateFontCursor(display: *mut Display, shape: c_uint) -> Cursor;
    pub fn XDefineCursor(display: *mut Display, w: Window, cursor: Cursor) -> c_int;
    pub fn XFreeCursor(display: *mut Display, cursor: Cursor) -> c_int;
    pub fn XGetImage(
        display: *mut Display,
        d: Drawable,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        plane_mask: c_ulong,
        format: c_int,
    ) -> *mut XImage;
    pub fn XDestroyImage(ximage: *mut XImage) -> c_int;
    pub fn XSetSelectionOwner(display: *mut Display, selection: Atom, owner: Window, time: Time) -> c_int;
    pub fn XGetSelectionOwner(display: *mut Display, selection: Atom) -> Window;
    pub fn XConvertSelection(
        display: *mut Display,
        selection: Atom,
        target: Atom,
        property: Atom,
        requestor: Window,
        time: Time,
    ) -> c_int;

    // Xrandr
    pub fn XRRGetMonitors(display: *mut Display, window: Window, get_active: c_int, nmonitors: *mut c_int) -> *mut XRRMonitorInfo;
    pub fn XRRFreeMonitors(monitors: *mut XRRMonitorInfo);

    // Xrender
    pub fn XRenderFindStandardFormat(display: *mut Display, format: c_int) -> *mut XRenderPictFormat;

    // Xfixes
    pub fn XFixesQueryExtension(display: *mut Display, event_base: *mut c_int, error_base: *mut c_int) -> c_int;
    pub fn XFixesSelectSelectionInput(display: *mut Display, win: Window, selection: Atom, event_mask: c_ulong);
}

pub fn intern(dpy: *mut Display, name: &str) -> Atom {
    let c = CString::new(name).unwrap();
    unsafe { XInternAtom(dpy, c.as_ptr(), 0) }
}

pub fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
}

// ---- Cairo ----

pub const CAIRO_FORMAT_ARGB32: c_int = 0;
pub const CAIRO_OPERATOR_CLEAR: c_int = 0;
pub const CAIRO_OPERATOR_SOURCE: c_int = 1;
pub const CAIRO_OPERATOR_OVER: c_int = 2;
pub const CAIRO_LINE_CAP_ROUND: c_int = 1;
pub const CAIRO_LINE_JOIN_ROUND: c_int = 1;

extern "C" {
    pub fn cairo_image_surface_create(format: c_int, width: c_int, height: c_int) -> *mut cairo_surface_t;
    pub fn cairo_image_surface_create_for_data(
        data: *mut c_uchar,
        format: c_int,
        width: c_int,
        height: c_int,
        stride: c_int,
    ) -> *mut cairo_surface_t;
    pub fn cairo_image_surface_get_data(surface: *mut cairo_surface_t) -> *mut c_uchar;
    pub fn cairo_image_surface_get_width(surface: *mut cairo_surface_t) -> c_int;
    pub fn cairo_image_surface_get_height(surface: *mut cairo_surface_t) -> c_int;
    pub fn cairo_image_surface_get_stride(surface: *mut cairo_surface_t) -> c_int;
    pub fn cairo_surface_flush(surface: *mut cairo_surface_t);
    pub fn cairo_surface_mark_dirty(surface: *mut cairo_surface_t);
    pub fn cairo_surface_destroy(surface: *mut cairo_surface_t);
    pub fn cairo_xlib_surface_create_with_xrender_format(
        dpy: *mut Display,
        drawable: Drawable,
        screen: *mut c_void,
        format: *mut XRenderPictFormat,
        width: c_int,
        height: c_int,
    ) -> *mut cairo_surface_t;
    pub fn XDefaultScreenOfDisplay(display: *mut Display) -> *mut c_void;

    pub fn cairo_create(target: *mut cairo_surface_t) -> *mut cairo_t;
    pub fn cairo_destroy(cr: *mut cairo_t);
    pub fn cairo_save(cr: *mut cairo_t);
    pub fn cairo_restore(cr: *mut cairo_t);
    pub fn cairo_identity_matrix(cr: *mut cairo_t);
    pub fn cairo_translate(cr: *mut cairo_t, tx: c_double, ty: c_double);
    pub fn cairo_scale(cr: *mut cairo_t, sx: c_double, sy: c_double);
    pub fn cairo_set_operator(cr: *mut cairo_t, op: c_int);
    pub fn cairo_set_source_rgba(cr: *mut cairo_t, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_set_source_surface(cr: *mut cairo_t, surface: *mut cairo_surface_t, x: c_double, y: c_double);
    pub fn cairo_paint(cr: *mut cairo_t);
    pub fn cairo_paint_with_alpha(cr: *mut cairo_t, alpha: c_double);
    pub fn cairo_new_path(cr: *mut cairo_t);
    pub fn cairo_new_sub_path(cr: *mut cairo_t);
    pub fn cairo_close_path(cr: *mut cairo_t);
    pub fn cairo_move_to(cr: *mut cairo_t, x: c_double, y: c_double);
    pub fn cairo_line_to(cr: *mut cairo_t, x: c_double, y: c_double);
    pub fn cairo_arc(cr: *mut cairo_t, xc: c_double, yc: c_double, radius: c_double, angle1: c_double, angle2: c_double);
    pub fn cairo_rectangle(cr: *mut cairo_t, x: c_double, y: c_double, w: c_double, h: c_double);
    pub fn cairo_fill(cr: *mut cairo_t);
    pub fn cairo_stroke(cr: *mut cairo_t);
    pub fn cairo_clip(cr: *mut cairo_t);
    pub fn cairo_set_line_width(cr: *mut cairo_t, width: c_double);
    pub fn cairo_set_line_cap(cr: *mut cairo_t, cap: c_int);
    pub fn cairo_set_line_join(cr: *mut cairo_t, join: c_int);
}

// ---- Pango & PangoCairo ----

pub const PANGO_SCALE: c_int = 1024;
pub const PANGO_ALIGN_LEFT: c_int = 0;
pub const PANGO_ALIGN_CENTER: c_int = 1;
pub const PANGO_ALIGN_RIGHT: c_int = 2;
pub const PANGO_ELLIPSIZE_NONE: c_int = 0;
pub const PANGO_ELLIPSIZE_END: c_int = 3;
pub const PANGO_WRAP_WORD_CHAR: c_int = 2;
pub const PANGO_WEIGHT_LIGHT: c_int = 300;
pub const PANGO_WEIGHT_NORMAL: c_int = 400;
pub const PANGO_WEIGHT_SEMIBOLD: c_int = 600;
pub const PANGO_WEIGHT_BOLD: c_int = 700;

extern "C" {
    pub fn pango_cairo_create_layout(cr: *mut cairo_t) -> *mut PangoLayout;
    pub fn pango_cairo_show_layout(cr: *mut cairo_t, layout: *mut PangoLayout);
    pub fn pango_font_description_from_string(str_: *const c_char) -> *mut PangoFontDescription;
    pub fn pango_font_description_set_absolute_size(desc: *mut PangoFontDescription, size: c_double);
    pub fn pango_font_description_set_weight(desc: *mut PangoFontDescription, weight: c_int);
    pub fn pango_font_description_free(desc: *mut PangoFontDescription);
    pub fn pango_layout_set_font_description(layout: *mut PangoLayout, desc: *const PangoFontDescription);
    pub fn pango_layout_set_text(layout: *mut PangoLayout, text: *const c_char, length: c_int);
    pub fn pango_layout_set_width(layout: *mut PangoLayout, width: c_int);
    pub fn pango_layout_set_height(layout: *mut PangoLayout, height: c_int);
    pub fn pango_layout_set_alignment(layout: *mut PangoLayout, alignment: c_int);
    pub fn pango_layout_set_ellipsize(layout: *mut PangoLayout, ellipsize: c_int);
    pub fn pango_layout_set_wrap(layout: *mut PangoLayout, wrap: c_int);
    pub fn pango_layout_set_single_paragraph_mode(layout: *mut PangoLayout, setting: c_int);
    pub fn pango_layout_get_pixel_size(layout: *mut PangoLayout, width: *mut c_int, height: *mut c_int);
    pub fn g_object_unref(object: *mut c_void);
    pub fn g_error_free(error: *mut GError);
}

// ---- GdkPixbuf ----

pub const GDK_INTERP_BILINEAR: c_int = 2;

extern "C" {
    pub fn gdk_pixbuf_new_from_file_at_scale(
        filename: *const c_char,
        width: c_int,
        height: c_int,
        preserve_aspect_ratio: c_int,
        error: *mut *mut GError,
    ) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_new_from_file(filename: *const c_char, error: *mut *mut GError) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_scale_simple(
        src: *const GdkPixbuf,
        dest_width: c_int,
        dest_height: c_int,
        interp_type: c_int,
    ) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_get_width(pixbuf: *const GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_height(pixbuf: *const GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_rowstride(pixbuf: *const GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_n_channels(pixbuf: *const GdkPixbuf) -> c_int;
    pub fn gdk_pixbuf_get_pixels(pixbuf: *const GdkPixbuf) -> *const c_uchar;
    pub fn gdk_pixbuf_save(
        pixbuf: *mut GdkPixbuf,
        filename: *const c_char,
        type_: *const c_char,
        error: *mut *mut GError,
        ...
    ) -> c_int;
}
