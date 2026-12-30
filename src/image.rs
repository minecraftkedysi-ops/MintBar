//! Resim ve Linux simge teması yükleyici (GdkPixbuf → premultiplied BGRA32).
use crate::sys::*;
use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// Premultiplied BGRA32 piksel dizisi: (veriler, genişlik, yükseklik).
pub type Pixels = (Vec<u8>, u32, u32);

static ICON_THEME: OnceLock<String> = OnceLock::new();
static ICON_CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

fn active_icon_theme() -> &'static str {
    ICON_THEME.get_or_init(|| {
        Command::new("gsettings")
            .args(["get", "org.cinnamon.desktop.interface", "icon-theme"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Mint-Y".into())
    })
}

/// Dosyadan resim okur; en uzun kenarı `max_side` piksele sığdırır.
pub fn from_file(path: &str, max_side: u32) -> Option<Pixels> {
    let c = CString::new(path).ok()?;
    unsafe {
        let mut err: *mut GError = std::ptr::null_mut();
        let pb = if max_side > 0 {
            gdk_pixbuf_new_from_file_at_scale(c.as_ptr(), max_side as i32, max_side as i32, 1, &mut err)
        } else {
            gdk_pixbuf_new_from_file(c.as_ptr(), &mut err)
        };
        if !err.is_null() {
            g_error_free(err);
        }
        if pb.is_null() {
            return None;
        }
        let out = pixbuf_to_bgra(pb);
        g_object_unref(pb as *mut c_void);
        out
    }
}

/// Bellekten resim okur (PNG/JPG/WebP/SVG).
pub fn from_bytes(bytes: &[u8], max_side: u32) -> Option<Pixels> {
    if bytes.is_empty() {
        return None;
    }
    let tmp = std::env::temp_dir().join(format!(
        "mintbar_img_{}_{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&tmp, bytes).ok()?;
    let res = from_file(&tmp.to_string_lossy(), max_side);
    let _ = std::fs::remove_file(&tmp);
    res
}

/// GdkPixbuf verisini premultiplied BGRA32'ye çevirir.
unsafe fn pixbuf_to_bgra(pb: *const GdkPixbuf) -> Option<Pixels> {
    let w = gdk_pixbuf_get_width(pb) as u32;
    let h = gdk_pixbuf_get_height(pb) as u32;
    let stride = gdk_pixbuf_get_rowstride(pb) as usize;
    let ch = gdk_pixbuf_get_n_channels(pb) as usize;
    let ptr = gdk_pixbuf_get_pixels(pb);
    if w == 0 || h == 0 || ptr.is_null() || (ch != 3 && ch != 4) {
        return None;
    }
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let row = std::slice::from_raw_parts(ptr.add(y * stride), w as usize * ch);
        for x in 0..w as usize {
            let (r, g, b, a) = if ch == 4 {
                (row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3])
            } else {
                (row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 255)
            };
            let i = (y * w as usize + x) * 4;
            let af = a as u16;
            out[i] = ((b as u16 * af + 127) / 255) as u8;
            out[i + 1] = ((g as u16 * af + 127) / 255) as u8;
            out[i + 2] = ((r as u16 * af + 127) / 255) as u8;
            out[i + 3] = a;
        }
    }
    Some((out, w, h))
}

/// Dosyayı küçültüp/dönüştürüp JPG veya PNG kaydeder.
pub fn save_as(src: &str, dst: &str, format: &str, max_side: u32) -> bool {
    let Ok(csrc) = CString::new(src) else { return false };
    let Ok(cdst) = CString::new(dst) else { return false };
    let fmt = if format == "jpg" { "jpeg" } else { format };
    let Ok(cfmt) = CString::new(fmt) else { return false };
    unsafe {
        let mut err: *mut GError = std::ptr::null_mut();
        let pb = if max_side > 0 {
            gdk_pixbuf_new_from_file_at_scale(csrc.as_ptr(), max_side as i32, max_side as i32, 1, &mut err)
        } else {
            gdk_pixbuf_new_from_file(csrc.as_ptr(), &mut err)
        };
        if !err.is_null() {
            g_error_free(err);
            err = std::ptr::null_mut();
        }
        if pb.is_null() {
            return false;
        }
        let ok = gdk_pixbuf_save(pb, cdst.as_ptr(), cfmt.as_ptr(), &mut err, std::ptr::null::<i8>()) != 0;
        if !err.is_null() {
            g_error_free(err);
        }
        g_object_unref(pb as *mut c_void);
        ok
    }
}

/// Linux simge adından (veya tam yoldan) dosya yolunu bulur.
pub fn find_icon(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    if Path::new(name).is_file() {
        return Some(name.into());
    }
    {
        let mut cache = ICON_CACHE.lock().unwrap();
        if let Some(hit) = cache.get_or_insert_with(HashMap::new).get(name) {
            return hit.clone();
        }
    }
    let found = search_icon(name);
    ICON_CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(name.into(), found.clone());
    found
}

fn search_icon(name: &str) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let theme = active_icon_theme();
    let base_theme = theme.split('-').take(2).collect::<Vec<_>>().join("-");
    let themes = [theme, base_theme.as_str(), "Mint-Y", "Mint-X", "Papirus", "Adwaita", "hicolor"];
    let roots = [
        format!("{home}/.local/share/icons"),
        "/usr/share/icons".into(),
        "/var/lib/flatpak/exports/share/icons".into(),
    ];
    let sizes = ["48x48", "64x64", "scalable", "96x96", "128x128", "32x32", "256x256", "24x24"];
    let cats = ["apps", "places", "categories", "mimetypes", "devices", "actions", "status"];
    let exts = ["png", "svg", "xpm"];

    // Önce doğrudan /usr/share/pixmaps
    for ext in exts {
        let p = format!("/usr/share/pixmaps/{name}.{ext}");
        if Path::new(&p).is_file() {
            return Some(p);
        }
    }
    let direct = format!("/usr/share/pixmaps/{name}");
    if Path::new(&direct).is_file() {
        return Some(direct);
    }

    // Simge temaları içinde ara (Mint-Y'de apps/48 veya 48x48/apps düzeni olabilir)
    for root in &roots {
        for t in themes {
            if t.is_empty() {
                continue;
            }
            let tdir = format!("{root}/{t}");
            if !Path::new(&tdir).is_dir() {
                continue;
            }
            // Mint-Y biçimi: <tema>/apps/48/<ad>.png veya <tema>/apps/symbolic/...
            for cat in cats {
                for sz in ["48", "64", "96", "32", "24", "scalable"] {
                    for ext in exts {
                        let p = format!("{tdir}/{cat}/{sz}/{name}.{ext}");
                        if Path::new(&p).is_file() {
                            return Some(p);
                        }
                    }
                }
            }
            // Standart FreeDesktop biçimi: <tema>/<boyut>/<kategori>/<ad>.png
            for sz in sizes {
                for cat in cats {
                    for ext in exts {
                        let p = format!("{tdir}/{sz}/{cat}/{name}.{ext}");
                        if Path::new(&p).is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn icon_pixels(name: &str, size: u32) -> Option<Pixels> {
    let path = find_icon(name)?;
    from_file(&path, size)
}
