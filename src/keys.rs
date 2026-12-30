//! Küresel X11 kısayolları: Alt+Boşluk (Arama), Super+Shift+C (Renk seçici), Ctrl+Esc (Başlat).
//! Hiçbir tuş kaydedilmez.
use crate::sys::*;
use std::sync::atomic::AtomicBool;

pub const START: u32 = 1002;
pub const ESCAPE: u32 = 1003;
pub const FIND: u32 = 1009;
pub const PICK: u32 = 1011;

pub static PANEL_OPEN: AtomicBool = AtomicBool::new(false);

pub struct Hotkeys {
    pub find_code: KeyCode,
    pub pick_code: KeyCode,
    pub esc_code: KeyCode,
}

impl Hotkeys {
    pub fn grab(dpy: *mut Display, root: Window) -> Hotkeys {
        unsafe {
            let find_code = XKeysymToKeycode(dpy, XK_space);
            let pick_code = XKeysymToKeycode(dpy, XK_c);
            let esc_code = XKeysymToKeycode(dpy, XK_Escape);
            // CapsLock (LockMask) ve NumLock (Mod2Mask) kombinasyonlarıyla birlikte yakala
            for extra in [0, LockMask, Mod2Mask, LockMask | Mod2Mask] {
                if find_code != 0 {
                    XGrabKey(dpy, find_code as i32, Mod1Mask | extra, root, 0, GrabModeAsync, GrabModeAsync);
                }
                if pick_code != 0 {
                    XGrabKey(dpy, pick_code as i32, Mod4Mask | ShiftMask | extra, root, 0, GrabModeAsync, GrabModeAsync);
                }
                if esc_code != 0 {
                    XGrabKey(dpy, esc_code as i32, ControlMask | extra, root, 0, GrabModeAsync, GrabModeAsync);
                }
            }
            XFlush(dpy);
            Hotkeys { find_code, pick_code, esc_code }
        }
    }

    /// Kök pencereye gelen KeyPress olayını kısayol mesajına çevirir.
    pub fn match_key(&self, ev: &XKeyEvent) -> Option<u32> {
        let mods = ev.state & !(LockMask | Mod2Mask);
        let code = ev.keycode as KeyCode;
        if code == self.find_code && (mods & Mod1Mask) != 0 && (mods & ControlMask) == 0 {
            Some(FIND)
        } else if code == self.pick_code && (mods & Mod4Mask) != 0 && (mods & ShiftMask) != 0 {
            Some(PICK)
        } else if code == self.esc_code && (mods & ControlMask) != 0 && (mods & ShiftMask) == 0 {
            Some(START)
        } else {
            None
        }
    }
}
