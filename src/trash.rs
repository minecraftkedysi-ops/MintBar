//! Dosyayı FreeDesktop Çöp Kutusu'na gönderir (`gio trash`), istenince geri alır. Kalıcı silme hiç yapılmaz.
use crate::shell;
use crate::sys;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

pub enum Job {
    Delete(String),
    Undo,
}

pub enum Done {
    Deleted(String),
    Restored(String),
    Failed(String),
}

pub static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

struct Gone {
    orig: PathBuf,
    name: String,
}

pub fn start(message: u32) -> Sender<Job> {
    let (jobs, inbox) = channel();
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let mut gone: Vec<Gone> = vec![];
        while let Ok(job) = inbox.recv() {
            let done = match job {
                Job::Delete(path) => {
                    let p = PathBuf::from(&path);
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
                    let ok = Command::new("gio").args(["trash", &path]).status().is_ok_and(|s| s.success());
                    if ok && !p.exists() {
                        gone.push(Gone { orig: p, name: name.clone() });
                        Done::Deleted(name)
                    } else {
                        Done::Failed(format!("{name} çöp kutusuna taşınamadı"))
                    }
                }
                Job::Undo => {
                    let Some(g) = gone.pop() else { continue };
                    if restore_from_trash(&g.orig) && g.orig.exists() {
                        Done::Restored(g.name)
                    } else {
                        Done::Failed(format!("{} geri alınamadı, Çöp Kutusu'na bak", g.name))
                    }
                }
            };
            DONE.lock().unwrap().push(done);
            sys::notify(message, 0);
        }
    });
    jobs
}

fn restore_from_trash(orig: &Path) -> bool {
    let trash = shell::home_dir().join(".local/share/Trash");
    let info_dir = trash.join("info");
    let files_dir = trash.join("files");
    let target = orig.to_string_lossy();
    let Ok(entries) = fs::read_dir(&info_dir) else { return false };
    let mut best: Option<(std::time::SystemTime, PathBuf, PathBuf)> = None;
    for entry in entries.flatten() {
        let info_path = entry.path();
        if info_path.extension().and_then(|e| e.to_str()) != Some("trashinfo") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&info_path) else { continue };
        let path_line = text.lines().find_map(|l| l.strip_prefix("Path="));
        if path_line.is_some_and(|p| decode_percent(p) == target) {
            let stem = info_path.file_stem().unwrap_or_default();
            let file_path = files_dir.join(stem);
            if file_path.exists() {
                let mtime = entry.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                if best.as_ref().is_none_or(|b| mtime > b.0) {
                    best = Some((mtime, file_path, info_path));
                }
            }
        }
    }
    if let Some((_, file_path, info_path)) = best {
        if fs::rename(&file_path, orig).is_ok() {
            let _ = fs::remove_file(&info_path);
            return true;
        }
    }
    false
}

fn decode_percent(s: &str) -> String {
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
